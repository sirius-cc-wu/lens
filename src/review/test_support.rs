use std::{
    collections::{HashMap, HashSet},
    fs,
    future::Future,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    pin::Pin,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex,
    },
};

use axum::{
    body::{Body, HttpBody},
    http::{header, Request, StatusCode},
    response::Response,
    Router,
};
use serde_json::{json, Value};
use tokio::sync::{watch as tokio_watch, Notify};
use tower::ServiceExt;

use super::{
    routes::router,
    snapshot::build_review_snapshot,
    state::{ReviewAppState, ReviewAppStateInit},
    types::{
        Anchor, BranchKey, ChangedFile, CommentBody, CommentId, CommentState, CommitSha,
        FileStatus, LineRange, ReviewComment, ReviewRecord, SectionKey, Severity, SnapshotId,
        WorktreeRoot,
    },
    BaseObject, ClockPort, GitError, GitPort, ReviewStorePort, StoreError, WorktreeIdentity,
    WorktreeSnapshot,
};
use crate::viewer::{content_security_policy, renderer_client};

pub(crate) const TEST_TOKEN: &str = "deadbeef01234567deadbeef01234567";
pub(crate) const DEFAULT_TIMESTAMP: &str = "2026-12-26T00:00:00Z";

static NEXT_TEMP_DIR_ID: AtomicU64 = AtomicU64::new(1);

pub(crate) struct ConfigurableGit {
    state: Mutex<Result<WorktreeSnapshot, String>>,
    current_branch: Mutex<BranchKey>,
    base_objects: Mutex<HashMap<String, Result<BaseObject, String>>>,
    read_base_calls: Mutex<Vec<(CommitSha, String)>>,
    poll_observer: Option<Arc<Notify>>,
}

impl ConfigurableGit {
    pub(crate) fn new(snapshot: WorktreeSnapshot) -> Self {
        let branch = snapshot.branch.clone();
        Self {
            state: Mutex::new(Ok(snapshot)),
            current_branch: Mutex::new(branch),
            base_objects: Mutex::new(HashMap::new()),
            read_base_calls: Mutex::new(Vec::new()),
            poll_observer: None,
        }
    }

    pub(crate) fn with_poll_observer(mut self, notify: Arc<Notify>) -> Self {
        self.poll_observer = Some(notify);
        self
    }

    pub(crate) fn set_snapshot(&self, snapshot: WorktreeSnapshot) {
        *self.current_branch.lock().unwrap() = snapshot.branch.clone();
        *self.state.lock().unwrap() = Ok(snapshot);
    }

    pub(crate) fn set_branch_only(&self, branch: BranchKey) {
        *self.current_branch.lock().unwrap() = branch;
    }

    pub(crate) fn set_inspect_error(&self, message: &str) {
        *self.state.lock().unwrap() = Err(message.to_owned());
    }

    pub(crate) fn set_base_object(&self, path: &str, object: BaseObject) {
        self.base_objects
            .lock()
            .unwrap()
            .insert(path.to_owned(), Ok(object));
    }

    pub(crate) fn set_base_error(&self, path: &str, message: &str) {
        self.base_objects
            .lock()
            .unwrap()
            .insert(path.to_owned(), Err(message.to_owned()));
    }

    pub(crate) fn read_base_calls(&self) -> Vec<(CommitSha, String)> {
        self.read_base_calls.lock().unwrap().clone()
    }
}

impl GitPort for ConfigurableGit {
    fn inspect_worktree<'a>(
        &'a self,
        _invocation_directory: &'a Path,
        _target: Option<&'a Path>,
        _explicit_base: Option<&'a str>,
    ) -> Pin<Box<dyn Future<Output = Result<WorktreeSnapshot, GitError>> + Send + 'a>> {
        let result = self.state.lock().unwrap().clone();
        let observer = self.poll_observer.clone();
        Box::pin(async move {
            if let Some(notify) = observer {
                notify.notify_one();
            }
            result.map_err(GitError::UnresolvableBase)
        })
    }

    fn inspect_worktree_identity<'a>(
        &'a self,
        _invocation_directory: &'a Path,
        _target: Option<&'a Path>,
    ) -> Pin<Box<dyn Future<Output = Result<WorktreeIdentity, GitError>> + Send + 'a>> {
        let result = self
            .state
            .lock()
            .unwrap()
            .clone()
            .map(|ws| WorktreeIdentity {
                worktree: ws.worktree,
                git_common_dir: ws.git_common_dir,
                branch: ws.branch,
                tracked_paths: ws.tracked_paths,
                visible_untracked_paths: ws.visible_untracked_paths,
            });
        Box::pin(async move { result.map_err(GitError::UnresolvableBase) })
    }

    fn current_branch<'a>(
        &'a self,
        _worktree: &'a Path,
    ) -> Pin<Box<dyn Future<Output = Result<BranchKey, GitError>> + Send + 'a>> {
        let branch = self.current_branch.lock().unwrap().clone();
        Box::pin(async move { Ok(branch) })
    }

    fn read_base_text<'a>(
        &'a self,
        _root: &'a WorktreeRoot,
        merge_base: &'a CommitSha,
        path: &'a str,
        _max_bytes: usize,
    ) -> Pin<Box<dyn Future<Output = Result<BaseObject, GitError>> + Send + 'a>> {
        self.read_base_calls
            .lock()
            .unwrap()
            .push((merge_base.clone(), path.to_owned()));
        let result = self
            .base_objects
            .lock()
            .unwrap()
            .get(path)
            .cloned()
            .unwrap_or(Ok(BaseObject::Absent));
        Box::pin(async move { result.map_err(GitError::CommandFailed) })
    }
}

pub(crate) struct InMemoryStore {
    records: Mutex<HashMap<String, ReviewRecord>>,
    saved: Mutex<Vec<ReviewRecord>>,
    fail_save: AtomicBool,
}

impl InMemoryStore {
    pub(crate) fn new() -> Self {
        Self {
            records: Mutex::new(HashMap::new()),
            saved: Mutex::new(Vec::new()),
            fail_save: AtomicBool::new(false),
        }
    }

    pub(crate) fn with_record(self, record: ReviewRecord) -> Self {
        self.records
            .lock()
            .unwrap()
            .insert(record.branch.to_string(), record);
        self
    }

    pub(crate) fn set_fail_save(&self, fail: bool) {
        self.fail_save.store(fail, Ordering::SeqCst);
    }

    pub(crate) fn saved_records(&self) -> Vec<ReviewRecord> {
        self.saved.lock().unwrap().clone()
    }

    pub(crate) fn last_saved(&self) -> Option<ReviewRecord> {
        self.saved.lock().unwrap().last().cloned()
    }
}

impl ReviewStorePort for InMemoryStore {
    fn load<'a>(
        &'a self,
        worktree: &'a WorktreeRoot,
        branch: &'a BranchKey,
    ) -> Pin<Box<dyn Future<Output = Result<ReviewRecord, StoreError>> + Send + 'a>> {
        let key = branch.to_string();
        let record = self
            .records
            .lock()
            .unwrap()
            .get(&key)
            .cloned()
            .unwrap_or_else(|| ReviewRecord::new(worktree, branch.clone()));
        Box::pin(async move { Ok(record) })
    }

    fn save<'a>(
        &'a self,
        worktree: &'a WorktreeRoot,
        record: &'a ReviewRecord,
    ) -> Pin<Box<dyn Future<Output = Result<(), StoreError>> + Send + 'a>> {
        if self.fail_save.load(Ordering::SeqCst) {
            let err = StoreError::Io {
                path: worktree.to_string(),
                reason: "disk full".to_owned(),
            };
            return Box::pin(async move { Err(err) });
        }
        self.records
            .lock()
            .unwrap()
            .insert(record.branch.to_string(), record.clone());
        self.saved.lock().unwrap().push(record.clone());
        Box::pin(async move { Ok(()) })
    }
}

pub(crate) struct FixedClock {
    timestamp: String,
}

impl FixedClock {
    pub(crate) fn new(timestamp: &str) -> Self {
        Self {
            timestamp: timestamp.to_owned(),
        }
    }
}

impl ClockPort for FixedClock {
    fn now_rfc3339(&self) -> String {
        self.timestamp.clone()
    }
}

pub(crate) struct TempWorktree {
    dir: PathBuf,
    worktree: WorktreeRoot,
    guarded_paths: Mutex<Vec<PathBuf>>,
}

impl TempWorktree {
    pub(crate) fn new(prefix: &str) -> Self {
        let seq = NEXT_TEMP_DIR_ID.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("lens-review-{prefix}-{}-{seq}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("temp worktree directory should be creatable");
        let worktree = WorktreeRoot::new(dir.clone()).expect("temp worktree should resolve");
        Self {
            dir,
            worktree,
            guarded_paths: Mutex::new(Vec::new()),
        }
    }

    pub(crate) fn path(&self) -> &Path {
        &self.dir
    }

    pub(crate) fn root(&self) -> &WorktreeRoot {
        &self.worktree
    }

    pub(crate) fn write(&self, rel: &str, bytes: &[u8]) -> PathBuf {
        let path = self.worktree.as_path().join(rel);
        fs::create_dir_all(path.parent().expect("file path should have parent"))
            .expect("parent directory should be creatable");
        fs::write(&path, bytes).expect("fixture file should be writable");
        path
    }

    pub(crate) fn write_mode(&self, rel: &str, bytes: &[u8], mode: u32) -> PathBuf {
        let path = self.write(rel, bytes);
        self.chmod_guarded(&path, mode);
        path
    }

    pub(crate) fn chmod_guarded(&self, path: &Path, mode: u32) {
        self.guarded_paths.lock().unwrap().push(path.to_path_buf());
        fs::set_permissions(path, fs::Permissions::from_mode(mode))
            .expect("fixture permissions should update");
    }
}

impl Drop for TempWorktree {
    fn drop(&mut self) {
        let tracked = self
            .guarded_paths
            .get_mut()
            .unwrap_or_else(|e| e.into_inner());
        for path in tracked.iter().rev() {
            if let Ok(meta) = fs::symlink_metadata(path) {
                let restore = if meta.is_dir() { 0o700 } else { 0o600 };
                let _ = fs::set_permissions(path, fs::Permissions::from_mode(restore));
            }
        }
        let _ = fs::remove_dir_all(&self.dir);
    }
}

pub(crate) struct SnapshotBuilder {
    branch: BranchKey,
    base: String,
    merge_base: CommitSha,
    head_sha: CommitSha,
    tracked_paths: HashSet<String>,
    visible_untracked_paths: HashSet<String>,
    changed_files: Vec<ChangedFile>,
}

impl SnapshotBuilder {
    pub(crate) fn new() -> Self {
        Self {
            branch: BranchKey::named("refs/heads/main").expect("default branch should be valid"),
            base: "origin/main".to_owned(),
            merge_base: CommitSha::new("0".repeat(40)).expect("default merge base should be valid"),
            head_sha: CommitSha::new("a".repeat(40)).expect("default sha should be valid"),
            tracked_paths: HashSet::new(),
            visible_untracked_paths: HashSet::new(),
            changed_files: Vec::new(),
        }
    }

    pub(crate) fn branch(mut self, branch: &str) -> Self {
        self.branch = BranchKey::named(branch).expect("branch ref should be valid");
        self
    }

    pub(crate) fn base(mut self, base: &str) -> Self {
        self.base = base.to_owned();
        self
    }

    pub(crate) fn merge_base(mut self, sha: impl Into<String>) -> Self {
        self.merge_base = CommitSha::new(sha.into()).expect("merge base sha should be valid");
        self
    }

    pub(crate) fn head_sha(mut self, sha: impl Into<String>) -> Self {
        self.head_sha = CommitSha::new(sha.into()).expect("sha should be valid");
        self
    }

    pub(crate) fn added(mut self, path: &str) -> Self {
        self.changed_files.push(ChangedFile {
            path: path.to_owned(),
            status: FileStatus::Added,
        });
        self
    }

    pub(crate) fn modified(mut self, path: &str) -> Self {
        self.changed_files.push(ChangedFile {
            path: path.to_owned(),
            status: FileStatus::Modified,
        });
        self
    }

    pub(crate) fn deleted(mut self, path: &str) -> Self {
        self.changed_files.push(ChangedFile {
            path: path.to_owned(),
            status: FileStatus::Deleted,
        });
        self
    }

    pub(crate) fn renamed(mut self, path: &str, old_path: &str) -> Self {
        self.changed_files.push(ChangedFile {
            path: path.to_owned(),
            status: FileStatus::Renamed {
                old_path: old_path.to_owned(),
            },
        });
        self
    }

    pub(crate) fn tracked<I, S>(mut self, paths: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.tracked_paths.extend(paths.into_iter().map(Into::into));
        self
    }

    pub(crate) fn untracked<I, S>(mut self, paths: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.visible_untracked_paths
            .extend(paths.into_iter().map(Into::into));
        self
    }

    pub(crate) fn build(self, worktree: &WorktreeRoot) -> WorktreeSnapshot {
        WorktreeSnapshot {
            worktree: worktree.clone(),
            git_common_dir: worktree.as_path().join(".git"),
            branch: self.branch,
            base: self.base,
            merge_base: self.merge_base,
            head_sha: self.head_sha,
            tracked_paths: self.tracked_paths,
            visible_untracked_paths: self.visible_untracked_paths,
            changed_files: self.changed_files,
        }
    }
}

pub(crate) struct CommentBuilder {
    id: String,
    created_at: String,
    severity: Severity,
    state: CommentState,
    body: String,
    anchor: Anchor,
    anchor_hash: Option<String>,
    snippet: Option<String>,
    orphaned: bool,
}

impl CommentBuilder {
    pub(crate) fn new(id: &str) -> Self {
        Self {
            id: id.to_owned(),
            created_at: DEFAULT_TIMESTAMP.to_owned(),
            severity: Severity::Blocker,
            state: CommentState::Draft,
            body: format!("body {id}"),
            anchor: Anchor::File {
                path: "lib/app.rs".to_owned(),
            },
            anchor_hash: None,
            snippet: None,
            orphaned: false,
        }
    }

    pub(crate) fn created_at(mut self, timestamp: &str) -> Self {
        self.created_at = timestamp.to_owned();
        self
    }

    pub(crate) fn severity(mut self, severity: Severity) -> Self {
        self.severity = severity;
        self
    }

    pub(crate) fn published(mut self, sha: impl Into<String>) -> Self {
        self.state = CommentState::Published {
            snapshot_sha: CommitSha::new(sha.into()).expect("sha should be valid"),
            resolved: false,
        };
        self
    }

    pub(crate) fn resolved(mut self, resolved: bool) -> Self {
        if let CommentState::Published {
            resolved: current, ..
        } = &mut self.state
        {
            *current = resolved;
        } else {
            panic!("cannot mark a draft comment resolved");
        }
        self
    }

    pub(crate) fn body(mut self, body: &str) -> Self {
        self.body = body.to_owned();
        self
    }

    pub(crate) fn section(mut self, path: &str, heading_path: &[&str], occurrence: usize) -> Self {
        self.anchor = Anchor::Section {
            path: path.to_owned(),
            key: SectionKey {
                heading_path: heading_path.iter().map(|s| (*s).to_owned()).collect(),
                occurrence,
            },
        };
        self
    }

    pub(crate) fn lines(mut self, path: &str, start_line: usize, end_line: usize) -> Self {
        self.anchor = Anchor::Lines {
            path: path.to_owned(),
            range: LineRange::new(start_line, end_line).expect("line range should be valid"),
        };
        self
    }

    pub(crate) fn file(mut self, path: &str) -> Self {
        self.anchor = Anchor::File {
            path: path.to_owned(),
        };
        self
    }

    pub(crate) fn anchor_hash(mut self, hash: &str) -> Self {
        self.anchor_hash = Some(hash.to_owned());
        self
    }

    pub(crate) fn snippet(mut self, snippet: &str) -> Self {
        self.snippet = Some(snippet.to_owned());
        self
    }

    pub(crate) fn orphaned(mut self, orphaned: bool) -> Self {
        self.orphaned = orphaned;
        self
    }

    pub(crate) fn build(self) -> ReviewComment {
        ReviewComment {
            id: CommentId::new(&self.id).expect("comment id should be valid"),
            created_at: self.created_at,
            severity: self.severity,
            state: self.state,
            body: CommentBody::new(&self.body).expect("comment body should be valid"),
            anchor: self.anchor,
            anchor_hash: self.anchor_hash,
            snippet: self.snippet,
            orphaned: self.orphaned,
        }
    }
}

pub(crate) struct ReviewTestHarness {
    state: Arc<ReviewAppState>,
    router: Router,
    git: Arc<ConfigurableGit>,
    store: Arc<InMemoryStore>,
    _shutdown_tx: tokio_watch::Sender<bool>,
}

impl ReviewTestHarness {
    pub(crate) fn new(snapshot: WorktreeSnapshot) -> Self {
        let record = ReviewRecord::new(&snapshot.worktree, snapshot.branch.clone());
        Self::build(
            snapshot,
            record,
            ConfigurableGit::new,
            FixedClock::new(DEFAULT_TIMESTAMP),
            "http://127.0.0.1:1",
        )
    }

    pub(crate) fn with_plantuml_server(snapshot: WorktreeSnapshot, plantuml_server: &str) -> Self {
        let record = ReviewRecord::new(&snapshot.worktree, snapshot.branch.clone());
        Self::build(
            snapshot,
            record,
            ConfigurableGit::new,
            FixedClock::new(DEFAULT_TIMESTAMP),
            plantuml_server,
        )
    }

    pub(crate) fn with_record(snapshot: WorktreeSnapshot, record: ReviewRecord) -> Self {
        Self::build(
            snapshot,
            record,
            ConfigurableGit::new,
            FixedClock::new(DEFAULT_TIMESTAMP),
            "http://127.0.0.1:1",
        )
    }

    pub(crate) fn with_clock(snapshot: WorktreeSnapshot, clock: FixedClock) -> Self {
        let record = ReviewRecord::new(&snapshot.worktree, snapshot.branch.clone());
        Self::build(
            snapshot,
            record,
            ConfigurableGit::new,
            clock,
            "http://127.0.0.1:1",
        )
    }

    pub(crate) fn with_git(snapshot: WorktreeSnapshot, git: ConfigurableGit) -> Self {
        let record = ReviewRecord::new(&snapshot.worktree, snapshot.branch.clone());
        Self::build(
            snapshot,
            record,
            |_| git,
            FixedClock::new(DEFAULT_TIMESTAMP),
            "http://127.0.0.1:1",
        )
    }

    fn build<F>(
        snapshot: WorktreeSnapshot,
        record: ReviewRecord,
        make_git: F,
        clock: FixedClock,
        plantuml_server: &str,
    ) -> Self
    where
        F: FnOnce(WorktreeSnapshot) -> ConfigurableGit,
    {
        let git = Arc::new(make_git(snapshot.clone()));
        let store = Arc::new(InMemoryStore::new().with_record(record.clone()));
        let initial = build_review_snapshot(SnapshotId::new(1), snapshot);
        let (shutdown_tx, shutdown_rx) = tokio_watch::channel(false);
        let state = Arc::new(ReviewAppState::new(ReviewAppStateInit {
            git: git.clone(),
            store: store.clone(),
            clock: Arc::new(clock),
            explicit_base: None,
            initial_snapshot: initial,
            record,
            session_token: TEST_TOKEN.to_owned(),
            client: renderer_client().expect("renderer client should initialize"),
            plantuml_server: plantuml_server.to_owned(),
            shutdown_rx,
        }));
        let router = router(state.clone());
        Self {
            state,
            router,
            git,
            store,
            _shutdown_tx: shutdown_tx,
        }
    }

    pub(crate) fn state(&self) -> &Arc<ReviewAppState> {
        &self.state
    }

    pub(crate) fn git(&self) -> &Arc<ConfigurableGit> {
        &self.git
    }

    pub(crate) fn store(&self) -> &Arc<InMemoryStore> {
        &self.store
    }

    pub(crate) fn shutdown_rx(&self) -> tokio_watch::Receiver<bool> {
        self._shutdown_tx.subscribe()
    }

    pub(crate) fn shutdown(&self) {
        self._shutdown_tx.send_replace(true);
    }

    pub(crate) async fn unauthed_get(&self, uri: &str) -> Response {
        self.router
            .clone()
            .oneshot(Request::builder().uri(uri).body(Body::empty()).unwrap())
            .await
            .unwrap()
    }

    pub(crate) async fn unauthed_post_json(&self, uri: &str, body: Value) -> Response {
        self.router
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri(uri)
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(body.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap()
    }

    pub(crate) async fn get(&self, uri: &str) -> Response {
        let sep = if uri.contains('?') { '&' } else { '?' };
        self.router
            .clone()
            .oneshot(
                Request::builder()
                    .uri(format!("{uri}{sep}token={TEST_TOKEN}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap()
    }

    pub(crate) async fn get_json(&self, uri: &str) -> (StatusCode, Value) {
        let response = self.get(uri).await;
        let status = response.status();
        let json = response_json(response).await;
        (status, json)
    }

    pub(crate) async fn post_json(&self, uri: &str, body: Value) -> (StatusCode, Value) {
        self.send_json("POST", uri, body).await
    }

    pub(crate) async fn post_raw(&self, uri: &str, body: &str) -> (StatusCode, Value) {
        let response = self
            .router
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri(uri)
                    .header("X-Lens-Token", TEST_TOKEN)
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(body.to_owned()))
                    .unwrap(),
            )
            .await
            .unwrap();
        let status = response.status();
        let json = response_json(response).await;
        (status, json)
    }

    pub(crate) async fn patch_json(&self, uri: &str, body: Value) -> (StatusCode, Value) {
        self.send_json("PATCH", uri, body).await
    }

    pub(crate) async fn delete(&self, uri: &str) -> (StatusCode, Value) {
        let response = self
            .router
            .clone()
            .oneshot(
                Request::builder()
                    .method("DELETE")
                    .uri(uri)
                    .header("X-Lens-Token", TEST_TOKEN)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let status = response.status();
        let json = response_json(response).await;
        (status, json)
    }

    pub(crate) async fn send_json(
        &self,
        method: &str,
        uri: &str,
        body: Value,
    ) -> (StatusCode, Value) {
        let response = self
            .router
            .clone()
            .oneshot(
                Request::builder()
                    .method(method)
                    .uri(uri)
                    .header("X-Lens-Token", TEST_TOKEN)
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(body.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        let status = response.status();
        let json = response_json(response).await;
        (status, json)
    }

    pub(crate) fn push_snapshot(&self, ws: WorktreeSnapshot) -> SnapshotId {
        let id = self.state.allocate_snapshot_id();
        self.state.insert_snapshot(build_review_snapshot(id, ws));
        id
    }

    pub(crate) fn assert_security_headers(response: &Response) {
        assert_eq!(
            response
                .headers()
                .get(header::CONTENT_SECURITY_POLICY)
                .and_then(|v| v.to_str().ok()),
            Some(content_security_policy())
        );
        assert_eq!(
            response
                .headers()
                .get(header::REFERRER_POLICY)
                .and_then(|v| v.to_str().ok()),
            Some("no-referrer")
        );
        assert_eq!(
            response
                .headers()
                .get(header::CACHE_CONTROL)
                .and_then(|v| v.to_str().ok()),
            Some("no-store")
        );
    }
}

pub(crate) async fn response_text(response: Response) -> String {
    let mut body = response.into_body();
    let mut bytes = Vec::new();
    while let Some(chunk) = body.data().await {
        bytes.extend_from_slice(&chunk.unwrap());
    }
    String::from_utf8(bytes).unwrap()
}

async fn response_json(response: Response) -> Value {
    let text = response_text(response).await;
    serde_json::from_str(&text).unwrap()
}

pub(crate) fn section_comment_req(
    path: &str,
    heading_path: &[&str],
    occurrence: usize,
    severity: &str,
    body: &str,
    snapshot_id: u64,
) -> Value {
    json!({
        "anchor": {
            "kind": "section",
            "path": path,
            "heading_path": heading_path,
            "occurrence": occurrence
        },
        "severity": severity,
        "body": body,
        "snapshot_id": snapshot_id
    })
}

pub(crate) fn lines_comment_req(
    path: &str,
    start_line: usize,
    end_line: usize,
    severity: &str,
    body: &str,
    snapshot_id: u64,
) -> Value {
    json!({
        "anchor": {
            "kind": "lines",
            "path": path,
            "start_line": start_line,
            "end_line": end_line
        },
        "severity": severity,
        "body": body,
        "snapshot_id": snapshot_id
    })
}

pub(crate) fn file_comment_req(path: &str, severity: &str, body: &str, snapshot_id: u64) -> Value {
    json!({
        "anchor": {
            "kind": "file",
            "path": path
        },
        "severity": severity,
        "body": body,
        "snapshot_id": snapshot_id
    })
}

pub(crate) fn mark_section_req(
    path: &str,
    heading_path: &[&str],
    occurrence: usize,
    snapshot_id: u64,
) -> Value {
    json!({
        "path": path,
        "scope": {
            "kind": "section",
            "heading_path": heading_path,
            "occurrence": occurrence
        },
        "snapshot_id": snapshot_id
    })
}

pub(crate) fn mark_section_reviewed_req(
    path: &str,
    heading_path: &[&str],
    occurrence: usize,
    snapshot_id: u64,
    reviewed: bool,
) -> Value {
    json!({
        "path": path,
        "scope": {
            "kind": "section",
            "heading_path": heading_path,
            "occurrence": occurrence
        },
        "snapshot_id": snapshot_id,
        "reviewed": reviewed
    })
}

pub(crate) fn mark_file_req(path: &str, snapshot_id: u64) -> Value {
    json!({
        "path": path,
        "scope": { "kind": "file" },
        "snapshot_id": snapshot_id
    })
}

pub(crate) fn mark_file_reviewed_req(path: &str, snapshot_id: u64, reviewed: bool) -> Value {
    json!({
        "path": path,
        "scope": { "kind": "file" },
        "snapshot_id": snapshot_id,
        "reviewed": reviewed
    })
}
