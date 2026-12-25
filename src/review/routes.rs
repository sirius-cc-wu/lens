use std::{convert::Infallible, path::Path, sync::Arc, time::Duration};

use axum::{
    extract::{rejection::JsonRejection, OriginalUri, State},
    http::{header, HeaderValue, Request, StatusCode},
    middleware::{self, Next},
    response::{
        sse::{Event, KeepAlive, Sse},
        Html, IntoResponse, Response,
    },
    routing::{get, patch, post},
    Json, Router,
};
use futures_util::{stream, Stream};
use serde::{Deserialize, Serialize};
use tokio::sync::broadcast::error::RecvError;

use super::{
    comments, containment, export, page,
    sections::{
        compute_section_counts, evaluate_section_statuses, EvaluatedSection, SectionCounts,
    },
    snapshot::CachedFileEntry,
    state::{resync_sse_event, ReviewAppState, ReviewEvent},
    types::SnapshotId,
    views::{
        conflict_response, diagram, error_response, file_view, lookup_snapshot_for_view,
        query_param, resolve_entry_for_view, status_fields, ResolveEntryError, SnapshotLookup,
    },
    watch::sync_section_orders,
};
use crate::{
    target::{document_kind, DocumentKind},
    viewer::{
        content_security_policy, embedded_asset, katex_script, katex_stylesheet, mermaid_script,
    },
};

const TOKEN_HEADER: &str = "x-lens-token";
const SSE_KEEPALIVE_INTERVAL: Duration = Duration::from_secs(15);
const REVIEW_SCRIPT: &str = include_str!("../viewer/assets/review.js");
const REVIEW_COMMENTS_SCRIPT: &str = include_str!("../viewer/assets/review-comments.js");
const REVIEW_STYLESHEET: &str = include_str!("../viewer/assets/review.css");

#[derive(Clone, Debug, Serialize)]
struct FileEntryWire {
    path: String,
    status: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    old_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    section_counts: Option<SectionCounts>,
    orphaned_count: usize,
}

#[derive(Clone, Debug, Serialize)]
struct FilesResponse {
    base: String,
    branch: String,
    head_sha: String,
    short_head: String,
    snapshot_id: u64,
    branch_frozen: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pending_branch: Option<String>,
    specs_and_docs: Vec<FileEntryWire>,
    code_and_tests: Vec<FileEntryWire>,
}

#[derive(Debug, Deserialize)]
struct MarkReviewedRequest {
    path: String,
    scope: MarkReviewedScope,
    snapshot_id: u64,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum MarkReviewedScope {
    Section {
        heading_path: Vec<String>,
        occurrence: usize,
    },
    File,
}

#[derive(Debug, Serialize)]
struct MarkReviewedResponse {
    path: String,
    snapshot_id: u64,
    sections: Vec<EvaluatedSection>,
    section_counts: SectionCounts,
}

pub(crate) fn router(state: Arc<ReviewAppState>) -> Router {
    Router::new()
        .route("/", get(workbench_shell))
        .route("/review/files", get(list_files))
        .route("/review/view/*path", get(file_view))
        .route("/review/diagrams/:snapshot_id/:diagram_key", get(diagram))
        .route("/review/sections/reviewed", post(mark_reviewed))
        .route(
            "/review/comments",
            get(comments::list_comments).post(comments::create_comment),
        )
        .route(
            "/review/comments/publish-all",
            post(comments::publish_all_comments),
        )
        .route(
            "/review/comments/:id",
            patch(comments::update_comment).delete(comments::delete_comment),
        )
        .route(
            "/review/comments/:id/publish",
            post(comments::publish_comment),
        )
        .route("/review/export", get(export::export_handler))
        .route("/review/events", get(events_stream))
        .route("/review/context/reload", post(context_reload))
        .route("/review.js", get(review_script))
        .route("/review-comments.js", get(review_comments_script))
        .route("/review.css", get(review_stylesheet))
        .route("/katex.css", get(katex_stylesheet_route))
        .route("/katex.js", get(katex_script_route))
        .route("/mermaid.js", get(mermaid_script_route))
        .fallback(not_found_response)
        .layer(middleware::from_fn_with_state(
            state.clone(),
            review_auth_middleware,
        ))
        .with_state(state)
}

async fn review_auth_middleware<B>(
    State(state): State<Arc<ReviewAppState>>,
    request: Request<B>,
    next: Next<B>,
) -> Response {
    let provided = request
        .headers()
        .get(TOKEN_HEADER)
        .and_then(|value| value.to_str().ok())
        .or_else(|| query_param(request.uri(), "token"));
    let authorized = provided
        .map(|token| constant_time_eq(token.as_bytes(), state.session_token.as_bytes()))
        .unwrap_or(false);
    if !authorized {
        let mut response = StatusCode::UNAUTHORIZED.into_response();
        apply_security_headers(&mut response);
        return response;
    }

    let mut response = next.run(request).await;
    apply_security_headers(&mut response);
    response
}

fn apply_security_headers(response: &mut Response) {
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(content_security_policy()),
    );
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
}

pub(crate) fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&a, &b) in left.iter().zip(right.iter()) {
        diff |= a ^ b;
    }
    diff == 0
}

fn docs_first_group(path: &str) -> Option<u8> {
    if path.starts_with("docs/requirements/") {
        Some(0)
    } else if path.starts_with("docs/architecture/") {
        Some(1)
    } else if path.starts_with("docs/decisions/") {
        Some(2)
    } else if path.starts_with("docs/proposals/") {
        Some(3)
    } else if document_kind(Path::new(path)).is_some() {
        Some(4)
    } else {
        None
    }
}

fn build_files_response(
    state: &ReviewAppState,
    raw_snapshot_id: Option<&str>,
) -> Result<FilesResponse, String> {
    let (branch_frozen, pending_branch) = state.branch_context();
    let (reviewed_sections, orphaned_counts) = {
        let record = state.record.read().expect("record lock should not poison");
        let mut orphaned = std::collections::HashMap::<String, usize>::new();
        for comment in &record.comments {
            if comment.orphaned {
                *orphaned
                    .entry(comment.anchor.path().to_owned())
                    .or_insert(0) += 1;
            }
        }
        (record.sections.clone(), orphaned)
    };
    let cache = state
        .snapshots
        .read()
        .expect("snapshot cache lock should not poison");
    let head = cache.head();
    let snapshot = match raw_snapshot_id {
        Some(raw) => {
            let Ok(parsed) = raw.parse::<u64>() else {
                return Err(format!(
                    "Requested snapshot_id '{raw}' does not match active snapshot {}.",
                    head.id.get()
                ));
            };
            let requested_id = SnapshotId::new(parsed);
            cache
                .get_for_branch(requested_id, &head.branch)
                .ok_or_else(|| {
                    format!(
                        "Requested snapshot_id '{}' is unavailable for branch '{}'.",
                        requested_id.get(),
                        head.branch
                    )
                })?
        }
        None => head,
    };

    let mut docs_entries = Vec::new();
    let mut code_entries = Vec::new();
    for file in &snapshot.changed_files {
        let (status, old_path) = status_fields(&file.status);
        let section_counts = match snapshot.changed_contents.get(&file.path) {
            Some(CachedFileEntry::Text {
                sections: Some(sections),
                ..
            }) => {
                let evaluated =
                    evaluate_section_statuses(sections, reviewed_sections.get(&file.path));
                Some(compute_section_counts(&evaluated))
            }
            _ => None,
        };
        let orphaned_count = orphaned_counts.get(&file.path).copied().unwrap_or(0);
        let entry = FileEntryWire {
            path: file.path.clone(),
            status,
            old_path,
            section_counts,
            orphaned_count,
        };
        if let Some(group) = docs_first_group(&file.path) {
            docs_entries.push((group, entry));
        } else {
            code_entries.push(entry);
        }
    }
    docs_entries.sort_by(|(group_a, a), (group_b, b)| {
        group_a.cmp(group_b).then_with(|| a.path.cmp(&b.path))
    });
    code_entries.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(FilesResponse {
        base: snapshot.base.clone(),
        branch: snapshot.branch.to_string(),
        head_sha: snapshot.head_sha.as_str().to_owned(),
        short_head: snapshot.head_sha.short().to_owned(),
        snapshot_id: snapshot.id.get(),
        branch_frozen,
        pending_branch,
        specs_and_docs: docs_entries.into_iter().map(|(_, entry)| entry).collect(),
        code_and_tests: code_entries,
    })
}

async fn list_files(
    State(state): State<Arc<ReviewAppState>>,
    OriginalUri(uri): OriginalUri,
) -> Response {
    match build_files_response(&state, query_param(&uri, "snapshot_id")) {
        Ok(response) => Json(response).into_response(),
        Err(message) => conflict_response("snapshot_mismatch", message),
    }
}

async fn workbench_shell(State(state): State<Arc<ReviewAppState>>) -> Response {
    let shell = state.owned_shell_context();
    Html(page::render_workbench_shell(
        &shell.as_ref(&state.session_token),
        None,
    ))
    .into_response()
}

async fn not_found_response(State(state): State<Arc<ReviewAppState>>) -> Response {
    let shell = state.owned_shell_context();
    page::not_found_html(&shell.as_ref(&state.session_token))
}

async fn mark_reviewed(
    State(state): State<Arc<ReviewAppState>>,
    payload: Result<Json<MarkReviewedRequest>, JsonRejection>,
) -> Response {
    let Json(payload) = match payload {
        Ok(json) => json,
        Err(rejection) => {
            return error_response(
                StatusCode::BAD_REQUEST,
                "invalid_scope",
                rejection.body_text(),
            );
        }
    };
    let _guard = state.record_lock.lock().await;
    if state
        .context
        .read()
        .expect("context state lock should not poison")
        .branch_frozen
    {
        return conflict_response(
            "branch_changed",
            "Branch changed; reload review context before marking sections reviewed.".to_owned(),
        );
    }
    if containment::validate_relative_path(&payload.path).is_none() {
        return error_response(
            StatusCode::NOT_FOUND,
            "not_found",
            "Requested file is not available in this review session.".to_owned(),
        );
    }
    let raw_id = payload.snapshot_id.to_string();
    let meta = match lookup_snapshot_for_view(&state, Some(&raw_id), &payload.path) {
        SnapshotLookup::Found(meta) => meta,
        SnapshotLookup::Missing(message) => {
            return conflict_response("snapshot_mismatch", message);
        }
    };
    let entry = if meta.deleted {
        CachedFileEntry::Deleted
    } else {
        match resolve_entry_for_view(&state, &meta, &payload.path).await {
            Ok(entry) => entry,
            Err(ResolveEntryError::NotFound) => {
                return error_response(
                    StatusCode::NOT_FOUND,
                    "not_found",
                    "Requested file is not available in this review session.".to_owned(),
                );
            }
            Err(ResolveEntryError::SnapshotMismatch(message)) => {
                return conflict_response("snapshot_mismatch", message);
            }
        }
    };
    if !matches!(
        document_kind(Path::new(&payload.path)),
        Some(DocumentKind::Markdown)
    ) {
        return error_response(
            StatusCode::BAD_REQUEST,
            "invalid_scope",
            "Only Markdown text files support reviewed sections.".to_owned(),
        );
    }
    let CachedFileEntry::Text {
        sections: Some(sections),
        ..
    } = entry
    else {
        return error_response(
            StatusCode::BAD_REQUEST,
            "invalid_scope",
            "Deleted, oversized, or binary files cannot be marked reviewed.".to_owned(),
        );
    };

    let updates: Vec<(String, String)> = match payload.scope {
        MarkReviewedScope::File => sections
            .iter()
            .map(|sec| (sec.key_id.clone(), sec.hash.clone()))
            .collect(),
        MarkReviewedScope::Section {
            heading_path,
            occurrence,
        } => {
            let Some(section) = sections
                .iter()
                .find(|s| s.key.heading_path == heading_path && s.key.occurrence == occurrence)
            else {
                return error_response(
                    StatusCode::BAD_REQUEST,
                    "unknown_section",
                    "Requested section key does not exist in this snapshot.".to_owned(),
                );
            };
            vec![(section.key_id.clone(), section.hash.clone())]
        }
    };

    let mut next_record = state
        .record
        .read()
        .expect("record lock should not poison")
        .clone();
    let file_reviewed = next_record
        .sections
        .entry(payload.path.clone())
        .or_default();
    for (key_id, hash) in updates {
        file_reviewed.insert(key_id, hash);
    }
    if meta.is_head {
        next_record.section_orders.insert(
            payload.path.clone(),
            sections.iter().map(|s| s.key.clone()).collect(),
        );
    }
    if let Err(err) = state.store.save(&state.worktree, &next_record).await {
        return error_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            "store_error",
            err.to_string(),
        );
    }
    let evaluated = evaluate_section_statuses(&sections, next_record.sections.get(&payload.path));
    let section_counts = compute_section_counts(&evaluated);
    *state.record.write().expect("record lock should not poison") = next_record;
    let _ = state.events_tx.send(ReviewEvent::StateSynced);

    Json(MarkReviewedResponse {
        path: payload.path,
        snapshot_id: payload.snapshot_id,
        sections: evaluated,
        section_counts,
    })
    .into_response()
}

async fn events_stream(
    State(state): State<Arc<ReviewAppState>>,
) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    let rx = state.events_tx.subscribe();
    let shutdown_rx = state.shutdown_rx.clone();
    let stream = stream::unfold((rx, shutdown_rx), |(mut rx, mut shutdown_rx)| async move {
        if *shutdown_rx.borrow() {
            return None;
        }
        loop {
            tokio::select! {
                biased;
                changed = shutdown_rx.changed() => {
                    if changed.is_err() || *shutdown_rx.borrow() {
                        return None;
                    }
                }
                received = rx.recv() => match received {
                    Ok(event) => return Some((Ok(event.to_sse_event()), (rx, shutdown_rx))),
                    Err(RecvError::Lagged(_)) => return Some((Ok(resync_sse_event()), (rx, shutdown_rx))),
                    Err(RecvError::Closed) => return None,
                },
            }
        }
    });
    Sse::new(stream).keep_alive(
        KeepAlive::new()
            .interval(SSE_KEEPALIVE_INTERVAL)
            .text("keepalive"),
    )
}

async fn context_reload(State(state): State<Arc<ReviewAppState>>) -> Response {
    let _guard = state.record_lock.lock().await;
    let worktree_snapshot = match state
        .git
        .inspect_worktree(
            state.worktree.as_path(),
            None,
            state.explicit_base.as_deref(),
        )
        .await
    {
        Ok(snapshot) => snapshot,
        Err(err) => {
            return conflict_response("base_incompatible", err.to_string());
        }
    };
    let new_record = match state
        .store
        .load(&worktree_snapshot.worktree, &worktree_snapshot.branch)
        .await
    {
        Ok(record) => record,
        Err(err) => {
            return error_response(
                StatusCode::INTERNAL_SERVER_ERROR,
                "store_error",
                err.to_string(),
            );
        }
    };
    let new_id = state
        .snapshots
        .write()
        .expect("snapshot cache lock should not poison")
        .allocate_id();
    let (new_snapshot, new_record, record_changed) = match tokio::task::spawn_blocking(move || {
        let snapshot = super::snapshot::build_review_snapshot(new_id, worktree_snapshot);
        let mut updated_record = new_record;
        let orders_changed = sync_section_orders(&mut updated_record, &snapshot);
        let orphans_changed =
            comments::recompute_orphaned_comments_for_snapshot(&mut updated_record, &snapshot);
        (snapshot, updated_record, orders_changed || orphans_changed)
    })
    .await
    {
        Ok(result) => result,
        Err(err) => {
            return error_response(
                StatusCode::INTERNAL_SERVER_ERROR,
                "snapshot_error",
                err.to_string(),
            );
        }
    };
    let mut final_record = new_record;
    if record_changed
        && state
            .store
            .save(&state.worktree, &final_record)
            .await
            .is_err()
    {
        final_record = state
            .store
            .load(&state.worktree, &new_snapshot.branch)
            .await
            .unwrap_or(final_record);
    }
    state
        .snapshots
        .write()
        .expect("snapshot cache lock should not poison")
        .clear_and_reset(new_snapshot);
    *state.record.write().expect("record lock should not poison") = final_record;
    {
        let mut ctx = state
            .context
            .write()
            .expect("context state lock should not poison");
        ctx.generation = ctx.generation.saturating_add(1);
        ctx.branch_frozen = false;
        ctx.pending_branch = None;
    }
    let _ = state.events_tx.send(ReviewEvent::StateSynced);
    match build_files_response(&state, None) {
        Ok(response) => Json(response).into_response(),
        Err(message) => {
            error_response(StatusCode::INTERNAL_SERVER_ERROR, "snapshot_error", message)
        }
    }
}

async fn review_script() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "text/javascript; charset=utf-8")],
        embedded_asset(REVIEW_SCRIPT),
    )
}

async fn review_comments_script() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "text/javascript; charset=utf-8")],
        embedded_asset(REVIEW_COMMENTS_SCRIPT),
    )
}

async fn review_stylesheet() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "text/css; charset=utf-8")],
        embedded_asset(REVIEW_STYLESHEET),
    )
}

async fn katex_stylesheet_route() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "text/css; charset=utf-8")],
        katex_stylesheet(),
    )
}

async fn katex_script_route() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "text/javascript; charset=utf-8")],
        katex_script(),
    )
}

async fn mermaid_script_route() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "text/javascript; charset=utf-8")],
        mermaid_script(),
    )
}

#[cfg(test)]
mod tests {
    use std::{
        collections::HashSet,
        ffi::CString,
        fs,
        future::Future,
        net::TcpListener,
        os::unix::{ffi::OsStrExt, fs::symlink, fs::PermissionsExt},
        path::{Path, PathBuf},
        pin::Pin,
        sync::{
            atomic::{AtomicBool, Ordering},
            Arc, Mutex,
        },
        time::Duration,
    };

    use axum::{
        body::{Body, HttpBody},
        http::{header, Request, StatusCode},
        routing::get,
        Router,
    };
    use futures_util::StreamExt;
    use tokio::sync::watch as tokio_watch;
    use tower::ServiceExt;

    use super::router;
    use crate::{
        review::{
            containment::MAX_REVIEW_FILE_BYTES,
            git::GitError,
            page::diagram_key,
            snapshot::build_review_snapshot,
            state::{ReviewAppState, ReviewEvent},
            store::StoreError,
            types::{
                BranchKey, ChangedFile, CommitSha, FileStatus, ReviewRecord, SnapshotId,
                WorktreeRoot,
            },
            GitPort, ReviewStorePort, SystemClock, WorktreeIdentity, WorktreeSnapshot,
        },
        viewer::{content_security_policy, renderer_client},
    };

    const TEST_TOKEN: &str = "deadbeef01234567deadbeef01234567";

    struct FakeGit {
        snapshot: WorktreeSnapshot,
    }

    impl GitPort for FakeGit {
        fn inspect_worktree<'a>(
            &'a self,
            _invocation_directory: &'a Path,
            _target: Option<&'a Path>,
            _explicit_base: Option<&'a str>,
        ) -> Pin<Box<dyn Future<Output = Result<WorktreeSnapshot, GitError>> + Send + 'a>> {
            let snapshot = self.snapshot.clone();
            Box::pin(async move { Ok(snapshot) })
        }

        fn inspect_worktree_identity<'a>(
            &'a self,
            _invocation_directory: &'a Path,
            _target: Option<&'a Path>,
        ) -> Pin<Box<dyn Future<Output = Result<WorktreeIdentity, GitError>> + Send + 'a>> {
            let identity = WorktreeIdentity {
                worktree: self.snapshot.worktree.clone(),
                git_common_dir: self.snapshot.git_common_dir.clone(),
                branch: self.snapshot.branch.clone(),
                tracked_paths: self.snapshot.tracked_paths.clone(),
                visible_untracked_paths: self.snapshot.visible_untracked_paths.clone(),
            };
            Box::pin(async move { Ok(identity) })
        }

        fn current_branch<'a>(
            &'a self,
            _worktree: &'a Path,
        ) -> Pin<Box<dyn Future<Output = Result<BranchKey, GitError>> + Send + 'a>> {
            let branch = self.snapshot.branch.clone();
            Box::pin(async move { Ok(branch) })
        }
    }

    struct MemoryStore {
        records: Mutex<std::collections::HashMap<String, ReviewRecord>>,
        fail_save: AtomicBool,
    }

    impl MemoryStore {
        fn new() -> Self {
            Self {
                records: Mutex::new(std::collections::HashMap::new()),
                fail_save: AtomicBool::new(false),
            }
        }

        fn set_fail_save(&self, fail: bool) {
            self.fail_save.store(fail, Ordering::SeqCst);
        }
    }

    impl ReviewStorePort for MemoryStore {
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
            Box::pin(async move { Ok(()) })
        }
    }

    struct Fixture {
        root: PathBuf,
        worktree: WorktreeRoot,
    }

    impl Fixture {
        fn new(name: &str) -> Self {
            let root = std::env::temp_dir()
                .join(format!("lens-review-routes-{}-{name}", std::process::id()));
            let _ = fs::remove_dir_all(&root);
            fs::create_dir_all(&root).unwrap();
            let worktree = WorktreeRoot::new(root.clone()).unwrap();
            Self { root, worktree }
        }

        fn write(&self, rel: &str, data: &[u8]) -> PathBuf {
            let path = self.worktree.as_path().join(rel);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, data).unwrap();
            path
        }

        fn snapshot(
            &self,
            tracked: Vec<&str>,
            untracked: Vec<&str>,
            changed: Vec<ChangedFile>,
            base: &str,
            branch: &str,
        ) -> WorktreeSnapshot {
            WorktreeSnapshot {
                worktree: self.worktree.clone(),
                git_common_dir: self.worktree.as_path().join(".git"),
                branch: BranchKey::named(branch).unwrap(),
                base: base.to_owned(),
                head_sha: CommitSha::new("a".repeat(40)).unwrap(),
                tracked_paths: tracked.into_iter().map(str::to_owned).collect(),
                visible_untracked_paths: untracked.into_iter().map(str::to_owned).collect(),
                changed_files: changed,
            }
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    fn build_state(
        snapshot: WorktreeSnapshot,
        plantuml_server: String,
    ) -> (
        Arc<ReviewAppState>,
        Arc<MemoryStore>,
        tokio_watch::Sender<bool>,
    ) {
        let git = Arc::new(FakeGit {
            snapshot: snapshot.clone(),
        });
        let store = Arc::new(MemoryStore::new());
        let record = ReviewRecord::new(&snapshot.worktree, snapshot.branch.clone());
        let initial = build_review_snapshot(SnapshotId::new(1), snapshot);
        let (shutdown_tx, shutdown_rx) = tokio_watch::channel(false);
        let state = Arc::new(ReviewAppState::new(
            git,
            store.clone(),
            Arc::new(SystemClock),
            None,
            initial,
            record,
            TEST_TOKEN.to_owned(),
            renderer_client().unwrap(),
            plantuml_server,
            shutdown_rx,
        ));
        (state, store, shutdown_tx)
    }

    fn build_router(snapshot: WorktreeSnapshot, plantuml_server: String) -> Router {
        let (state, _, _tx) = build_state(snapshot, plantuml_server);
        router(state)
    }

    fn authed_get(uri: &str) -> Request<Body> {
        let sep = if uri.contains('?') { '&' } else { '?' };
        Request::builder()
            .uri(format!("{uri}{sep}token={TEST_TOKEN}"))
            .body(Body::empty())
            .unwrap()
    }

    fn authed_post(uri: &str, body: serde_json::Value) -> Request<Body> {
        Request::builder()
            .method("POST")
            .uri(uri)
            .header("X-Lens-Token", TEST_TOKEN)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap()
    }

    fn authed_post_raw(uri: &str, body: &str) -> Request<Body> {
        Request::builder()
            .method("POST")
            .uri(uri)
            .header("X-Lens-Token", TEST_TOKEN)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_owned()))
            .unwrap()
    }

    async fn body_string(response: axum::response::Response) -> String {
        let mut body = response.into_body();
        let mut bytes = Vec::new();
        while let Some(chunk) = body.data().await {
            bytes.extend_from_slice(&chunk.unwrap());
        }
        String::from_utf8(bytes).unwrap()
    }

    fn assert_security_headers(response: &axum::response::Response) {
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

    async fn mock_server(server: Router) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::Server::from_tcp(listener)
                .unwrap()
                .serve(server.into_make_service())
                .await
                .unwrap();
        });
        format!("http://{addr}")
    }

    #[tokio::test]
    async fn unauthenticated_requests_including_unknown_paths_then_return_401_with_headers() {
        let f = Fixture::new("unauth");
        let app = build_router(
            f.snapshot(vec![], vec![], vec![], "origin/main", "refs/heads/main"),
            "http://127.0.0.1:1".to_owned(),
        );
        for path in [
            "/",
            "/review/files",
            "/review/view/docs/a.md",
            "/review/diagrams/1/0123456789abcdef",
            "/review/events",
            "/review.js",
            "/review.css",
            "/katex.css",
            "/katex.js",
            "/mermaid.js",
            "/no-such-route",
        ] {
            let res = app
                .clone()
                .oneshot(Request::builder().uri(path).body(Body::empty()).unwrap())
                .await
                .unwrap();
            assert_eq!(res.status(), StatusCode::UNAUTHORIZED, "path {path}");
            assert_security_headers(&res);
        }
    }

    #[tokio::test]
    async fn review_files_then_sorts_docs_first_with_renamed_old_path() {
        let f = Fixture::new("docs-first");
        let changed = vec![
            ChangedFile {
                path: "tests/app.rs".to_owned(),
                status: FileStatus::Added,
            },
            ChangedFile {
                path: "src/lib.rs".to_owned(),
                status: FileStatus::Modified,
            },
            ChangedFile {
                path: "README.MD".to_owned(),
                status: FileStatus::Modified,
            },
            ChangedFile {
                path: "docs/proposals/p.md".to_owned(),
                status: FileStatus::Added,
            },
            ChangedFile {
                path: "docs/decisions/adr-001.md".to_owned(),
                status: FileStatus::Modified,
            },
            ChangedFile {
                path: "docs/architecture/a.md".to_owned(),
                status: FileStatus::Modified,
            },
            ChangedFile {
                path: "docs/requirements/z.md".to_owned(),
                status: FileStatus::Renamed {
                    old_path: "docs/old.md".to_owned(),
                },
            },
            ChangedFile {
                path: "docs/requirements/a.md".to_owned(),
                status: FileStatus::Deleted,
            },
            ChangedFile {
                path: "diagrams/flow.PUML".to_owned(),
                status: FileStatus::Added,
            },
        ];
        let app = build_router(
            f.snapshot(vec![], vec![], changed, "origin/main", "refs/heads/feat"),
            "http://127.0.0.1:1".to_owned(),
        );
        let res = app.oneshot(authed_get("/review/files")).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        assert_security_headers(&res);
        let json: serde_json::Value = serde_json::from_str(&body_string(res).await).unwrap();
        assert_eq!(json["base"], "origin/main");
        assert_eq!(json["branch"], "refs/heads/feat");
        assert_eq!(json["snapshot_id"], 1);
        assert_eq!(json["short_head"], "aaaaaaa");
        assert_eq!(json["branch_frozen"], false);
        let docs: Vec<&str> = json["specs_and_docs"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["path"].as_str().unwrap())
            .collect();
        assert_eq!(
            docs,
            vec![
                "docs/requirements/a.md",
                "docs/requirements/z.md",
                "docs/architecture/a.md",
                "docs/decisions/adr-001.md",
                "docs/proposals/p.md",
                "README.MD",
                "diagrams/flow.PUML",
            ]
        );
        assert_eq!(json["specs_and_docs"][1]["status"], "renamed");
        assert_eq!(json["specs_and_docs"][1]["old_path"], "docs/old.md");
        assert_eq!(json["specs_and_docs"][0]["status"], "deleted");
        assert!(json["specs_and_docs"][0].get("old_path").is_none());
        let code: Vec<&str> = json["code_and_tests"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["path"].as_str().unwrap())
            .collect();
        assert_eq!(code, vec!["src/lib.rs", "tests/app.rs"]);
    }

    #[tokio::test]
    async fn review_files_with_snapshot_id_then_returns_requested_snapshot_and_rejects_unknown() {
        let f = Fixture::new("files-by-snapshot");
        f.write("docs/spec.md", b"# One\nVersion 1\n");
        let snap1_ws = f.snapshot(
            vec!["docs/spec.md"],
            vec![],
            vec![ChangedFile {
                path: "docs/spec.md".to_owned(),
                status: FileStatus::Modified,
            }],
            "origin/main",
            "refs/heads/main",
        );
        let (state, _, _tx) = build_state(snap1_ws.clone(), "http://127.0.0.1:1".to_owned());
        let mut snap2_ws = snap1_ws;
        snap2_ws.head_sha = CommitSha::new("b".repeat(40)).unwrap();
        snap2_ws.changed_files.push(ChangedFile {
            path: "docs/extra.md".to_owned(),
            status: FileStatus::Added,
        });
        f.write("docs/extra.md", b"# Extra\n");
        snap2_ws.tracked_paths.insert("docs/extra.md".to_owned());
        state
            .snapshots
            .write()
            .unwrap()
            .insert(build_review_snapshot(SnapshotId::new(2), snap2_ws));

        let app = router(state);
        let snap1_res = app
            .clone()
            .oneshot(authed_get("/review/files?snapshot_id=1"))
            .await
            .unwrap();
        assert_eq!(snap1_res.status(), StatusCode::OK);
        let snap1_json: serde_json::Value =
            serde_json::from_str(&body_string(snap1_res).await).unwrap();
        assert_eq!(snap1_json["snapshot_id"], 1);
        assert_eq!(snap1_json["head_sha"], "a".repeat(40));
        assert_eq!(snap1_json["short_head"], "aaaaaaa");
        assert_eq!(snap1_json["specs_and_docs"].as_array().unwrap().len(), 1);

        let missing_res = app
            .clone()
            .oneshot(authed_get("/review/files?snapshot_id=99"))
            .await
            .unwrap();
        assert_eq!(missing_res.status(), StatusCode::CONFLICT);
        let missing_json: serde_json::Value =
            serde_json::from_str(&body_string(missing_res).await).unwrap();
        assert_eq!(missing_json["error"], "snapshot_mismatch");

        let invalid_res = app
            .oneshot(authed_get("/review/files?snapshot_id=abc"))
            .await
            .unwrap();
        assert_eq!(invalid_res.status(), StatusCode::CONFLICT);
    }

    #[tokio::test]
    async fn preloaded_view_for_older_snapshot_then_stamps_displayed_snapshot_shell_metadata() {
        let f = Fixture::new("preloaded-old-snapshot");
        f.write("docs/spec.md", b"# Spec\nVersion 1\n");
        let snap1_ws = f.snapshot(
            vec!["docs/spec.md"],
            vec![],
            vec![ChangedFile {
                path: "docs/spec.md".to_owned(),
                status: FileStatus::Modified,
            }],
            "origin/main",
            "refs/heads/main",
        );
        let (state, _, _tx) = build_state(snap1_ws.clone(), "http://127.0.0.1:1".to_owned());
        let mut snap2_ws = snap1_ws;
        snap2_ws.base = "origin/release".to_owned();
        snap2_ws.head_sha = CommitSha::new("b".repeat(40)).unwrap();
        f.write("docs/spec.md", b"# Spec\nVersion 2\n");
        state
            .snapshots
            .write()
            .unwrap()
            .insert(build_review_snapshot(SnapshotId::new(2), snap2_ws));

        let app = router(state);
        let res = app
            .oneshot(authed_get("/review/view/docs/spec.md?snapshot_id=1"))
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let html = body_string(res).await;
        assert!(html.contains(r#"data-snapshot-id="1""#));
        assert!(html.contains(&format!(r#"data-head-sha="{}""#, "a".repeat(40))));
        assert!(html.contains(r#"data-base="origin/main""#));
        assert!(html.contains(r#"id="review-head">aaaaaaa</code>"#));
        assert!(html.contains("Version 1"));
    }

    #[tokio::test]
    async fn markdown_view_then_rewrites_tracked_dotfile_links_and_injects_tokens() {
        let f = Fixture::new("dotfile-links");
        f.write(
            "docs/spec.md",
            b"# Spec\n\n[CI](../.github/workflows/ci.yml#L12)\n[Code](../src/lib.rs#L10-L20)\n[Doc](other.md#sec-1)\n[Gone](deleted.md)\n\n```plantuml\n@startuml\nA -> B\n@enduml\n```\n",
        );
        f.write(".github/workflows/ci.yml", b"name: ci\n");
        f.write("src/lib.rs", b"fn main() {}\n");
        f.write("docs/other.md", b"# Other\n");
        let app = build_router(
            f.snapshot(
                vec![
                    "docs/spec.md",
                    ".github/workflows/ci.yml",
                    "src/lib.rs",
                    "docs/other.md",
                ],
                vec![],
                vec![ChangedFile {
                    path: "docs/deleted.md".to_owned(),
                    status: FileStatus::Deleted,
                }],
                "origin/main",
                "refs/heads/main",
            ),
            "http://127.0.0.1:1".to_owned(),
        );

        let html_res = app
            .clone()
            .oneshot(authed_get("/review/view/docs/spec.md"))
            .await
            .unwrap();
        assert_eq!(html_res.status(), StatusCode::OK);
        assert_security_headers(&html_res);
        let html = body_string(html_res).await;
        assert!(html.contains("<!doctype html>"));
        assert!(html.contains(&format!(
            r#"href="/review/view/.github/workflows/ci.yml?snapshot_id=1&token={TEST_TOKEN}#L12""#
        )));
        assert!(html.contains(&format!(
            r#"href="/review/view/src/lib.rs?snapshot_id=1&token={TEST_TOKEN}#L10-L20""#
        )));
        assert!(html.contains(&format!(
            r#"href="/review/view/docs/other.md?snapshot_id=1&token={TEST_TOKEN}#sec-1""#
        )));
        assert!(html.contains(&format!(
            r#"href="/review/view/docs/deleted.md?snapshot_id=1&token={TEST_TOKEN}""#
        )));
        let expected_key = diagram_key("docs/spec.md", 0);
        assert!(html.contains(&format!(
            r#"src="/review/diagrams/1/{expected_key}?token={TEST_TOKEN}""#
        )));

        let json_res = app
            .oneshot(authed_get("/review/view/docs/spec.md?format=json"))
            .await
            .unwrap();
        assert_eq!(json_res.status(), StatusCode::OK);
        let json: serde_json::Value = serde_json::from_str(&body_string(json_res).await).unwrap();
        assert_eq!(json["kind"], "markdown");
        assert_eq!(json["path"], "docs/spec.md");
        assert_eq!(json["snapshot_id"], 1);
        assert_eq!(json["head_sha"], "a".repeat(40));
        assert_eq!(json["sections"][0]["title"], "Spec");
        assert_eq!(json["sections"][0]["status"], "unreviewed");
        assert!(json["html"]
            .as_str()
            .unwrap()
            .contains(&format!("&token={TEST_TOKEN}#sec-1")));
    }

    #[tokio::test]
    async fn standalone_puml_view_then_renders_visual_diagram_and_escaped_line_numbered_source() {
        let f = Fixture::new("puml");
        f.write("diagrams/arch.puml", b"@startuml\nA -> B: <tag>\n@enduml\n");
        let app = build_router(
            f.snapshot(
                vec!["diagrams/arch.puml"],
                vec![],
                vec![],
                "origin/main",
                "refs/heads/main",
            ),
            "http://127.0.0.1:1".to_owned(),
        );
        let res = app
            .oneshot(authed_get("/review/view/diagrams/arch.puml?format=json"))
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let json: serde_json::Value = serde_json::from_str(&body_string(res).await).unwrap();
        assert_eq!(json["kind"], "plantuml");
        let html = json["html"].as_str().unwrap();
        let expected_key = diagram_key("diagrams/arch.puml", 0);
        assert!(html.contains(&format!(
            r#"src="/review/diagrams/1/{expected_key}?token={TEST_TOKEN}""#
        )));
        assert!(html.contains(r#"data-puml-tab="visual""#));
        assert!(html.contains(r#"data-puml-tab="source""#));
        assert!(html.contains(r##"<tr id="L2" class="source-line"><td class="line-num"><a href="#L2">2</a></td><td class="line-code">A -&gt; B: &lt;tag&gt;</td></tr>"##));
    }

    #[tokio::test]
    async fn percent_encoded_special_paths_then_resolve_and_reject_invalid_encodings() {
        let f = Fixture::new("percent-encoding");
        f.write("docs/space file.md", b"# Space\n");
        f.write("docs/100%.txt", b"percent\n");
        f.write("docs/c#.txt", b"hash\n");
        f.write("docs/report:section", b"colon\n");
        let app = build_router(
            f.snapshot(
                vec![
                    "docs/space file.md",
                    "docs/100%.txt",
                    "docs/c#.txt",
                    "docs/report:section",
                ],
                vec![],
                vec![],
                "origin/main",
                "refs/heads/main",
            ),
            "http://127.0.0.1:1".to_owned(),
        );

        for (uri, expected_text) in [
            ("/review/view/docs/space%20file.md?format=json", "Space"),
            ("/review/view/docs/100%25.txt?format=json", "percent"),
            ("/review/view/docs/c%23.txt?format=json", "hash"),
            ("/review/view/docs/report%3Asection?format=json", "colon"),
            ("/review/view/docs/report:section?format=json", "colon"),
        ] {
            let res = app.clone().oneshot(authed_get(uri)).await.unwrap();
            assert_eq!(res.status(), StatusCode::OK, "uri {uri}");
            assert!(body_string(res).await.contains(expected_text), "uri {uri}");
        }

        for bad in [
            "/review/view/docs/bad%ZZ.md",
            "/review/view/docs/bad%2",
            "/review/view//docs/space%20file.md",
            "/review/view/docs//100%25.txt",
            "/review/view/docs/%2E%2E/secret.md",
            "/review/view/.git/config",
            "/review/view/.GIT/config",
            "/review/view/",
        ] {
            let res = app.clone().oneshot(authed_get(bad)).await.unwrap();
            assert_eq!(res.status(), StatusCode::NOT_FOUND, "bad uri {bad}");
        }
    }

    #[tokio::test]
    async fn deleted_oversized_binary_and_containment_violations_then_return_expected_statuses() {
        let f = Fixture::new("notices-containment");
        f.write("big.bin", &vec![b'x'; MAX_REVIEW_FILE_BYTES as usize + 1]);
        f.write("small.bin", &[0u8, 1, 2]);
        let secret = f.write("unreadable.txt", b"secret");
        fs::set_permissions(&secret, fs::Permissions::from_mode(0o000)).unwrap();
        f.write(".hidden/secret.md", b"hidden");
        let real = f.write("real.txt", b"real");
        symlink(&real, f.worktree.as_path().join("link.txt")).unwrap();
        let fifo = f.worktree.as_path().join("pipe");
        let fifo_c = CString::new(fifo.as_os_str().as_bytes()).unwrap();
        // SAFETY: fifo_c is a valid NUL-terminated path in the test temp directory.
        assert_eq!(unsafe { libc::mkfifo(fifo_c.as_ptr(), 0o600) }, 0);
        fs::create_dir_all(f.worktree.as_path().join("dir")).unwrap();

        let app = build_router(
            f.snapshot(
                vec!["big.bin", "small.bin", "unreadable.txt", "missing.txt"],
                vec!["link.txt", "pipe", "dir", ".hidden/secret.md"],
                vec![ChangedFile {
                    path: "docs/removed.md".to_owned(),
                    status: FileStatus::Deleted,
                }],
                "origin/main",
                "refs/heads/main",
            ),
            "http://127.0.0.1:1".to_owned(),
        );

        let deleted = app
            .clone()
            .oneshot(authed_get("/review/view/docs/removed.md?format=json"))
            .await
            .unwrap();
        assert_eq!(deleted.status(), StatusCode::OK);
        let deleted_json: serde_json::Value =
            serde_json::from_str(&body_string(deleted).await).unwrap();
        assert_eq!(deleted_json["kind"], "deleted");

        let oversized = app
            .clone()
            .oneshot(authed_get("/review/view/big.bin?format=json"))
            .await
            .unwrap();
        assert_eq!(oversized.status(), StatusCode::OK);
        let oversized_json: serde_json::Value =
            serde_json::from_str(&body_string(oversized).await).unwrap();
        assert_eq!(oversized_json["kind"], "oversized");
        assert!(oversized_json["html"]
            .as_str()
            .unwrap()
            .contains("2097153 B"));

        let binary = app
            .clone()
            .oneshot(authed_get("/review/view/small.bin?format=json"))
            .await
            .unwrap();
        assert_eq!(binary.status(), StatusCode::OK);
        let binary_json: serde_json::Value =
            serde_json::from_str(&body_string(binary).await).unwrap();
        assert_eq!(binary_json["kind"], "binary");

        for blocked in [
            "/review/view/unreadable.txt",
            "/review/view/missing.txt",
            "/review/view/.hidden/secret.md",
            "/review/view/link.txt",
            "/review/view/pipe",
            "/review/view/dir",
            "/review/view/../../etc/passwd",
            "/review/view/../../etc/passwd?snapshot_id=999",
        ] {
            let res = app.clone().oneshot(authed_get(blocked)).await.unwrap();
            assert_eq!(res.status(), StatusCode::NOT_FOUND, "blocked {blocked}");
        }

        fs::set_permissions(&secret, fs::Permissions::from_mode(0o600)).unwrap();
    }

    #[tokio::test]
    async fn diagram_proxy_and_snapshot_mismatch_then_return_svg_404_409_and_502() {
        let f = Fixture::new("diagrams");
        f.write(
            "docs/d.md",
            b"```plantuml\n@startuml\nA -> B\n@enduml\n```\n",
        );
        let ok_server = mock_server(Router::new().route(
            "/svg/*encoded",
            get(|| async { ([(header::CONTENT_TYPE, "image/svg+xml")], "<svg>ok</svg>") }),
        ))
        .await;
        let snapshot = f.snapshot(
            vec!["docs/d.md"],
            vec![],
            vec![],
            "origin/main",
            "refs/heads/main",
        );
        let app = build_router(snapshot.clone(), format!("{ok_server}/"));

        let _ = app
            .clone()
            .oneshot(authed_get("/review/view/docs/d.md"))
            .await
            .unwrap();
        let key = diagram_key("docs/d.md", 0);

        let svg = app
            .clone()
            .oneshot(authed_get(&format!("/review/diagrams/1/{key}")))
            .await
            .unwrap();
        assert_eq!(svg.status(), StatusCode::OK);
        assert_eq!(body_string(svg).await, "<svg>ok</svg>");

        let missing = app
            .clone()
            .oneshot(authed_get("/review/diagrams/1/0000000000000000"))
            .await
            .unwrap();
        assert_eq!(missing.status(), StatusCode::NOT_FOUND);

        let wrong_snap = app
            .clone()
            .oneshot(authed_get(&format!("/review/diagrams/2/{key}")))
            .await
            .unwrap();
        assert_eq!(wrong_snap.status(), StatusCode::CONFLICT);

        let wrong_view_snap = app
            .clone()
            .oneshot(authed_get("/review/view/docs/d.md?snapshot_id=2"))
            .await
            .unwrap();
        assert_eq!(wrong_view_snap.status(), StatusCode::CONFLICT);
        assert_eq!(
            wrong_view_snap
                .headers()
                .get(header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok()),
            Some("text/html; charset=utf-8")
        );
        let wrong_view_html = body_string(wrong_view_snap).await;
        assert!(wrong_view_html.contains("<!doctype html>"));
        assert!(wrong_view_html.contains(r#"data-notice-kind="snapshot_mismatch""#));
        assert!(wrong_view_html.contains("snapshot_id &#x27;2&#x27; is unavailable"));

        let wrong_view_json = app
            .oneshot(authed_get(
                "/review/view/docs/d.md?format=json&snapshot_id=999",
            ))
            .await
            .unwrap();
        assert_eq!(wrong_view_json.status(), StatusCode::CONFLICT);
        assert_eq!(
            wrong_view_json
                .headers()
                .get(header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok()),
            Some("application/json")
        );
        let wrong_json: serde_json::Value =
            serde_json::from_str(&body_string(wrong_view_json).await).unwrap();
        assert_eq!(wrong_json["error"], "snapshot_mismatch");

        let fail_server = mock_server(Router::new().route(
            "/svg/*encoded",
            get(|| async { (StatusCode::SERVICE_UNAVAILABLE, "down") }),
        ))
        .await;
        let fail_app = build_router(snapshot, fail_server);
        let _ = fail_app
            .clone()
            .oneshot(authed_get("/review/view/docs/d.md"))
            .await
            .unwrap();
        let bad_gw = fail_app
            .oneshot(authed_get(&format!("/review/diagrams/1/{key}")))
            .await
            .unwrap();
        assert_eq!(bad_gw.status(), StatusCode::BAD_GATEWAY);
    }

    #[tokio::test]
    async fn workbench_shell_and_assets_then_escape_untrusted_strings_and_avoid_cdns() {
        let f = Fixture::new("escaping");
        f.write("docs/<xss>.md", b"# Safe\n<script>alert(1)</script>\n");
        let app = build_router(
            WorktreeSnapshot {
                worktree: f.worktree.clone(),
                git_common_dir: f.worktree.as_path().join(".git"),
                branch: BranchKey::named("refs/heads/<branch>").unwrap(),
                base: "<base>".to_owned(),
                head_sha: CommitSha::new("b".repeat(40)).unwrap(),
                tracked_paths: HashSet::from(["docs/<xss>.md".to_owned()]),
                visible_untracked_paths: HashSet::new(),
                changed_files: vec![ChangedFile {
                    path: "docs/<xss>.md".to_owned(),
                    status: FileStatus::Renamed {
                        old_path: "<old>.md".to_owned(),
                    },
                }],
            },
            "http://127.0.0.1:1".to_owned(),
        );

        let shell = app.clone().oneshot(authed_get("/")).await.unwrap();
        assert_eq!(shell.status(), StatusCode::OK);
        let shell_html = body_string(shell).await;
        assert!(shell_html.contains("&lt;base&gt;"));
        assert!(shell_html.contains("&lt;branch&gt;"));
        assert!(!shell_html.contains("<base>"));
        assert!(!shell_html.contains("<branch>"));
        assert!(!shell_html.contains("cdn."));
        assert!(shell_html.contains(&format!(r#"/katex.css?token={TEST_TOKEN}"#)));
        assert!(shell_html.contains(&format!(r#"/review.css?token={TEST_TOKEN}"#)));
        assert!(shell_html.contains(&format!(r#"/katex.js?token={TEST_TOKEN}"#)));
        assert!(shell_html.contains(&format!(r#"/mermaid.js?token={TEST_TOKEN}"#)));
        assert!(shell_html.contains(&format!(r#"/review.js?token={TEST_TOKEN}"#)));

        let view = app
            .clone()
            .oneshot(authed_get("/review/view/docs/%3Cxss%3E.md"))
            .await
            .unwrap();
        assert_eq!(view.status(), StatusCode::OK);
        let view_html = body_string(view).await;
        assert!(view_html.contains("&lt;xss&gt;.md"));
        assert!(view_html.contains("&lt;old&gt;.md"));
        assert!(view_html.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));
        assert!(!view_html.contains("<script>alert(1)</script>"));

        for (asset, content_type) in [
            ("/review.js", "text/javascript; charset=utf-8"),
            ("/review.css", "text/css; charset=utf-8"),
            ("/katex.css", "text/css; charset=utf-8"),
            ("/katex.js", "text/javascript; charset=utf-8"),
            ("/mermaid.js", "text/javascript; charset=utf-8"),
        ] {
            let res = app.clone().oneshot(authed_get(asset)).await.unwrap();
            assert_eq!(res.status(), StatusCode::OK, "asset {asset}");
            assert_eq!(
                res.headers()
                    .get(header::CONTENT_TYPE)
                    .and_then(|v| v.to_str().ok()),
                Some(content_type)
            );
            assert_security_headers(&res);
        }
    }

    #[tokio::test]
    async fn mark_reviewed_then_validates_scopes_errors_and_updates_sidebar_counts() {
        let f = Fixture::new("mark-reviewed");
        f.write("docs/spec.md", b"# One\nA\n# Two\nB\n");
        f.write(
            "docs/big.md",
            &vec![b'x'; MAX_REVIEW_FILE_BYTES as usize + 1],
        );
        f.write("docs/bin.md", &[0u8, 1, 2]);
        f.write("src/lib.rs", b"fn main() {}\n");

        let changed = vec![
            ChangedFile {
                path: "docs/spec.md".to_owned(),
                status: FileStatus::Modified,
            },
            ChangedFile {
                path: "docs/deleted.md".to_owned(),
                status: FileStatus::Deleted,
            },
            ChangedFile {
                path: "docs/big.md".to_owned(),
                status: FileStatus::Modified,
            },
            ChangedFile {
                path: "docs/bin.md".to_owned(),
                status: FileStatus::Modified,
            },
            ChangedFile {
                path: "src/lib.rs".to_owned(),
                status: FileStatus::Modified,
            },
        ];
        let (state, store, _tx) = build_state(
            f.snapshot(
                vec!["docs/spec.md", "docs/big.md", "docs/bin.md", "src/lib.rs"],
                vec![],
                changed,
                "origin/main",
                "refs/heads/main",
            ),
            "http://127.0.0.1:1".to_owned(),
        );
        let app = router(state.clone());

        let sec_ok = app
            .clone()
            .oneshot(authed_post(
                "/review/sections/reviewed",
                serde_json::json!({
                    "path": "docs/spec.md",
                    "scope": { "kind": "section", "heading_path": ["One"], "occurrence": 0 },
                    "snapshot_id": 1
                }),
            ))
            .await
            .unwrap();
        assert_eq!(sec_ok.status(), StatusCode::OK);
        let sec_json: serde_json::Value = serde_json::from_str(&body_string(sec_ok).await).unwrap();
        assert_eq!(sec_json["section_counts"]["reviewed"], 1);
        assert_eq!(sec_json["section_counts"]["unreviewed"], 1);

        let files = app
            .clone()
            .oneshot(authed_get("/review/files"))
            .await
            .unwrap();
        let files_json: serde_json::Value =
            serde_json::from_str(&body_string(files).await).unwrap();
        let spec_entry = files_json["specs_and_docs"]
            .as_array()
            .unwrap()
            .iter()
            .find(|entry| entry["path"] == "docs/spec.md")
            .expect("docs/spec.md should appear in specs_and_docs");
        assert_eq!(spec_entry["section_counts"]["reviewed"], 1);

        store.set_fail_save(true);
        let save_fail = app
            .clone()
            .oneshot(authed_post(
                "/review/sections/reviewed",
                serde_json::json!({
                    "path": "docs/spec.md",
                    "scope": { "kind": "file" },
                    "snapshot_id": 1
                }),
            ))
            .await
            .unwrap();
        assert_eq!(save_fail.status(), StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(
            state
                .record
                .read()
                .unwrap()
                .sections
                .get("docs/spec.md")
                .unwrap()
                .len(),
            1
        );
        store.set_fail_save(false);

        let file_ok = app
            .clone()
            .oneshot(authed_post(
                "/review/sections/reviewed",
                serde_json::json!({
                    "path": "docs/spec.md",
                    "scope": { "kind": "file" },
                    "snapshot_id": 1
                }),
            ))
            .await
            .unwrap();
        assert_eq!(file_ok.status(), StatusCode::OK);
        let file_json: serde_json::Value =
            serde_json::from_str(&body_string(file_ok).await).unwrap();
        assert_eq!(file_json["section_counts"]["reviewed"], 2);

        for invalid_payload in [
            serde_json::json!({ "path": "src/lib.rs", "scope": { "kind": "file" }, "snapshot_id": 1 }),
            serde_json::json!({ "path": "docs/deleted.md", "scope": { "kind": "file" }, "snapshot_id": 1 }),
            serde_json::json!({ "path": "docs/big.md", "scope": { "kind": "file" }, "snapshot_id": 1 }),
            serde_json::json!({ "path": "docs/bin.md", "scope": { "kind": "file" }, "snapshot_id": 1 }),
            serde_json::json!({ "path": "docs/spec.md", "scope": { "kind": "section", "heading_path": ["Missing"], "occurrence": 0 }, "snapshot_id": 1 }),
            serde_json::json!({ "path": "docs/spec.md", "scope": { "kind": "lines" }, "snapshot_id": 1 }),
        ] {
            let res = app
                .clone()
                .oneshot(authed_post("/review/sections/reviewed", invalid_payload))
                .await
                .unwrap();
            assert_eq!(res.status(), StatusCode::BAD_REQUEST);
        }

        let malformed = app
            .clone()
            .oneshot(authed_post_raw("/review/sections/reviewed", "{not-json"))
            .await
            .unwrap();
        assert_eq!(malformed.status(), StatusCode::BAD_REQUEST);
        let malformed_json: serde_json::Value =
            serde_json::from_str(&body_string(malformed).await).unwrap();
        assert_eq!(malformed_json["error"], "invalid_scope");

        let traversal = app
            .clone()
            .oneshot(authed_post(
                "/review/sections/reviewed",
                serde_json::json!({ "path": "../x.md", "scope": { "kind": "file" }, "snapshot_id": 1 }),
            ))
            .await
            .unwrap();
        assert_eq!(traversal.status(), StatusCode::NOT_FOUND);
        let traversal_json: serde_json::Value =
            serde_json::from_str(&body_string(traversal).await).unwrap();
        assert_eq!(traversal_json["error"], "not_found");

        let missing_entry = app
            .clone()
            .oneshot(authed_post(
                "/review/sections/reviewed",
                serde_json::json!({ "path": "docs/missing.md", "scope": { "kind": "file" }, "snapshot_id": 1 }),
            ))
            .await
            .unwrap();
        assert_eq!(missing_entry.status(), StatusCode::NOT_FOUND);
        let missing_json: serde_json::Value =
            serde_json::from_str(&body_string(missing_entry).await).unwrap();
        assert_eq!(missing_json["error"], "not_found");

        let wrong_snap = app
            .clone()
            .oneshot(authed_post(
                "/review/sections/reviewed",
                serde_json::json!({ "path": "docs/spec.md", "scope": { "kind": "file" }, "snapshot_id": 99 }),
            ))
            .await
            .unwrap();
        assert_eq!(wrong_snap.status(), StatusCode::CONFLICT);

        state.context.write().unwrap().branch_frozen = true;
        let frozen = app
            .oneshot(authed_post(
                "/review/sections/reviewed",
                serde_json::json!({ "path": "docs/spec.md", "scope": { "kind": "file" }, "snapshot_id": 1 }),
            ))
            .await
            .unwrap();
        assert_eq!(frozen.status(), StatusCode::CONFLICT);
        let frozen_json: serde_json::Value =
            serde_json::from_str(&body_string(frozen).await).unwrap();
        assert_eq!(frozen_json["error"], "branch_changed");
    }

    #[tokio::test]
    async fn marking_older_snapshot_then_reports_updated_on_head_and_enforces_viewed_cache() {
        let f = Fixture::new("old-snapshot-and-viewed");
        f.write("docs/spec.md", b"# One\nVersion 1\n");
        f.write("docs/cached.md", b"# Cached\nUnchanged\n");
        f.write("docs/uncached.md", b"# Uncached\nUnchanged\n");

        let snap1_ws = f.snapshot(
            vec!["docs/spec.md", "docs/cached.md", "docs/uncached.md"],
            vec![],
            vec![ChangedFile {
                path: "docs/spec.md".to_owned(),
                status: FileStatus::Modified,
            }],
            "origin/main",
            "refs/heads/main",
        );
        let (state, _, _tx) = build_state(snap1_ws.clone(), "http://127.0.0.1:1".to_owned());
        let app = router(state.clone());

        let cached_on_1 = app
            .clone()
            .oneshot(authed_get(
                "/review/view/docs/cached.md?snapshot_id=1&format=json",
            ))
            .await
            .unwrap();
        assert_eq!(cached_on_1.status(), StatusCode::OK);

        f.write("docs/spec.md", b"# One\nVersion 2\n");
        let snap2 = build_review_snapshot(SnapshotId::new(2), snap1_ws);
        state.snapshots.write().unwrap().insert(snap2);

        let mark_old = app
            .clone()
            .oneshot(authed_post(
                "/review/sections/reviewed",
                serde_json::json!({
                    "path": "docs/spec.md",
                    "scope": { "kind": "section", "heading_path": ["One"], "occurrence": 0 },
                    "snapshot_id": 1
                }),
            ))
            .await
            .unwrap();
        assert_eq!(mark_old.status(), StatusCode::OK);

        let head_view = app
            .clone()
            .oneshot(authed_get("/review/view/docs/spec.md?format=json"))
            .await
            .unwrap();
        let head_json: serde_json::Value =
            serde_json::from_str(&body_string(head_view).await).unwrap();
        assert_eq!(head_json["sections"][0]["status"], "updated");

        let cached_still_ok = app
            .clone()
            .oneshot(authed_get(
                "/review/view/docs/cached.md?snapshot_id=1&format=json",
            ))
            .await
            .unwrap();
        assert_eq!(cached_still_ok.status(), StatusCode::OK);

        let uncached_conflict = app
            .clone()
            .oneshot(authed_get(
                "/review/view/docs/uncached.md?snapshot_id=1&format=json",
            ))
            .await
            .unwrap();
        assert_eq!(uncached_conflict.status(), StatusCode::CONFLICT);

        let unauth_on_old = app
            .oneshot(authed_get(
                "/review/view/docs/secret.md?snapshot_id=1&format=json",
            ))
            .await
            .unwrap();
        assert_eq!(unauth_on_old.status(), StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn events_stream_then_emits_formatted_sse_frames_for_worktree_branch_and_sync() {
        let f = Fixture::new("sse-frames");
        let (state, _, _shutdown_tx) = build_state(
            f.snapshot(vec![], vec![], vec![], "origin/main", "refs/heads/feat-a"),
            "http://127.0.0.1:1".to_owned(),
        );
        let origin = mock_server(router(state.clone())).await;

        let client = reqwest::Client::new();
        let response = client
            .get(format!("{origin}/review/events?token={TEST_TOKEN}"))
            .send()
            .await
            .expect("sse request should connect");
        assert_eq!(response.status(), StatusCode::OK);
        let mut stream = response.bytes_stream();

        let _ = state.events_tx.send(ReviewEvent::WorktreeUpdated {
            snapshot_id: 2,
            head_sha: "b".repeat(40),
            short_head: "bbbbbbb".to_owned(),
            head_changed: true,
            changed_file_count: 3,
            updated_section_count: 2,
        });
        let _ = state.events_tx.send(ReviewEvent::BranchChanged {
            old_branch: "refs/heads/feat-a".to_owned(),
            new_branch: "refs/heads/feat-b".to_owned(),
        });
        let _ = state.events_tx.send(ReviewEvent::StateSynced);

        let mut collected = String::new();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
        while !collected.contains("event:state_synced\n") {
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            let chunk = tokio::time::timeout(remaining, stream.next())
                .await
                .expect("sse frames should arrive before timeout")
                .expect("sse stream should remain open")
                .expect("sse chunk should decode");
            collected.push_str(&String::from_utf8_lossy(&chunk));
        }

        assert!(collected.contains("event:worktree_updated\n"));
        assert!(collected.contains(&format!(
            r#"data:{{"snapshot_id":2,"head_sha":"{}","short_head":"bbbbbbb","head_changed":true,"changed_file_count":3,"updated_section_count":2}}"#,
            "b".repeat(40)
        )));
        assert!(collected.contains("event:branch_changed\n"));
        assert!(collected.contains(
            r#"data:{"old_branch":"refs/heads/feat-a","new_branch":"refs/heads/feat-b"}"#
        ));
        assert!(collected.contains("event:state_synced\ndata:{}"));
    }
}
