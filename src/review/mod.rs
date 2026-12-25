use std::{
    collections::HashSet,
    future::Future,
    net::TcpListener,
    path::{Path, PathBuf},
    pin::Pin,
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result};
use tokio::{
    sync::{oneshot, watch as tokio_watch},
    task::JoinHandle,
};

pub(crate) mod comments;
pub(crate) mod containment;
pub(crate) mod export;
pub(crate) mod git;
mod page;
pub(crate) mod routes;
pub(crate) mod sections;
pub(crate) mod snapshot;
mod state;
pub(crate) mod store;
pub(crate) mod types;
mod views;
pub(crate) mod watch;

use git::{GitCliAdapter, GitError};
use state::ReviewAppState;
use store::{resolve_state_dir, AtomicJsonReviewStore, StoreError};
use types::{BranchKey, ChangedFile, CommitSha, ReviewRecord, SnapshotId, WorktreeRoot};

pub(crate) const SHUTDOWN_DRAIN_TIMEOUT: Duration = Duration::from_millis(1000);

#[derive(Clone, Copy, Debug)]
pub(crate) struct WatchConfig {
    pub(crate) poll_interval: Duration,
    pub(crate) coalesce_window: Duration,
    pub(crate) max_coalesce_delay: Duration,
}

impl Default for WatchConfig {
    fn default() -> Self {
        Self {
            poll_interval: watch::POLL_INTERVAL,
            coalesce_window: watch::COALESCE_WINDOW,
            max_coalesce_delay: watch::MAX_COALESCE_DELAY,
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct WorktreeSnapshot {
    pub(crate) worktree: WorktreeRoot,
    pub(crate) git_common_dir: PathBuf,
    pub(crate) branch: BranchKey,
    pub(crate) base: String,
    pub(crate) head_sha: CommitSha,
    pub(crate) tracked_paths: HashSet<String>,
    pub(crate) visible_untracked_paths: HashSet<String>,
    pub(crate) changed_files: Vec<ChangedFile>,
}

#[derive(Clone, Debug)]
pub(crate) struct WorktreeIdentity {
    pub(crate) worktree: WorktreeRoot,
    pub(crate) git_common_dir: PathBuf,
    pub(crate) branch: BranchKey,
    pub(crate) tracked_paths: HashSet<String>,
    pub(crate) visible_untracked_paths: HashSet<String>,
}

pub(crate) trait GitPort: Send + Sync {
    fn inspect_worktree<'a>(
        &'a self,
        invocation_directory: &'a Path,
        target: Option<&'a Path>,
        explicit_base: Option<&'a str>,
    ) -> Pin<Box<dyn Future<Output = Result<WorktreeSnapshot, GitError>> + Send + 'a>>;

    fn inspect_worktree_identity<'a>(
        &'a self,
        invocation_directory: &'a Path,
        target: Option<&'a Path>,
    ) -> Pin<Box<dyn Future<Output = Result<WorktreeIdentity, GitError>> + Send + 'a>>;

    fn current_branch<'a>(
        &'a self,
        worktree: &'a Path,
    ) -> Pin<Box<dyn Future<Output = Result<BranchKey, GitError>> + Send + 'a>>;
}

pub(crate) trait ReviewStorePort: Send + Sync {
    fn load<'a>(
        &'a self,
        worktree: &'a WorktreeRoot,
        branch: &'a BranchKey,
    ) -> Pin<Box<dyn Future<Output = Result<ReviewRecord, StoreError>> + Send + 'a>>;

    fn save<'a>(
        &'a self,
        worktree: &'a WorktreeRoot,
        record: &'a ReviewRecord,
    ) -> Pin<Box<dyn Future<Output = Result<(), StoreError>> + Send + 'a>>;
}

pub(crate) trait ClockPort: Send + Sync {
    fn now_rfc3339(&self) -> String;
}

pub(crate) struct SystemClock;

impl ClockPort for SystemClock {
    fn now_rfc3339(&self) -> String {
        let elapsed = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        format_rfc3339_utc(elapsed.as_secs())
    }
}

pub(crate) fn format_rfc3339_utc(unix_seconds: u64) -> String {
    let days = (unix_seconds / 86_400) as i64;
    let seconds_of_day = unix_seconds % 86_400;
    let hour = seconds_of_day / 3_600;
    let minute = (seconds_of_day % 3_600) / 60;
    let second = seconds_of_day % 60;
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    (year, m as u32, d as u32)
}

#[derive(Debug)]
pub(crate) struct ReviewLaunchRequest {
    pub(crate) invocation_directory: PathBuf,
    pub(crate) path: Option<PathBuf>,
    pub(crate) base: Option<String>,
    pub(crate) plantuml_server: String,
    pub(crate) state_dir_override: Option<PathBuf>,
    pub(crate) xdg_state_home: Option<PathBuf>,
}

pub(crate) struct ReviewSession {
    view_url: String,
    server_task: JoinHandle<Result<()>>,
    watcher_task: JoinHandle<()>,
    shutdown_sender: Option<oneshot::Sender<()>>,
    shutdown_watch: tokio_watch::Sender<bool>,
}

impl ReviewSession {
    pub(crate) fn view_url(&self) -> &str {
        &self.view_url
    }

    pub(crate) async fn stop(mut self) {
        self.shutdown_watch.send_replace(true);
        if let Some(shutdown_sender) = self.shutdown_sender.take() {
            let _ = shutdown_sender.send(());
        }
        self.watcher_task.abort();
        let _ = tokio::time::timeout(SHUTDOWN_DRAIN_TIMEOUT, &mut self.server_task).await;
    }
}

impl Drop for ReviewSession {
    fn drop(&mut self) {
        self.shutdown_watch.send_replace(true);
        self.watcher_task.abort();
        self.server_task.abort();
    }
}

pub(crate) async fn start_review_session(request: ReviewLaunchRequest) -> Result<ReviewSession> {
    let git = Arc::new(GitCliAdapter);
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let invocation_directory = request.invocation_directory.clone();
    let state_dir_override = request.state_dir_override.clone();
    let xdg_state_home = request.xdg_state_home.clone();
    start_review_session_with(
        request,
        git,
        move |worktree, git_common_dir| {
            let invocation_directory = invocation_directory.clone();
            let state_dir_override = state_dir_override.clone();
            let xdg_state_home = xdg_state_home.clone();
            let home = home.clone();
            let worktree = worktree.clone();
            let git_common_dir = git_common_dir.to_path_buf();
            async move {
                let state_dir = resolve_state_dir(
                    &invocation_directory,
                    state_dir_override.as_deref(),
                    xdg_state_home.as_deref(),
                    home.as_deref(),
                )?;
                AtomicJsonReviewStore::new(state_dir, &worktree, &git_common_dir).await
            }
        },
        SystemClock,
        WatchConfig::default(),
    )
    .await
}

pub(crate) async fn export_review(
    path: Option<PathBuf>,
    format: export::ReviewExportFormat,
) -> Result<String> {
    export::export_review(path, format).await
}

pub(crate) async fn start_review_session_with<G, S, F, Fut, C>(
    request: ReviewLaunchRequest,
    git: Arc<G>,
    build_store: F,
    clock: C,
    watch_config: WatchConfig,
) -> Result<ReviewSession>
where
    G: GitPort + 'static,
    S: ReviewStorePort + 'static,
    F: FnOnce(&WorktreeRoot, &Path) -> Fut,
    Fut: Future<Output = Result<S, StoreError>>,
    C: ClockPort + 'static,
{
    let worktree_snapshot = git
        .inspect_worktree(
            &request.invocation_directory,
            request.path.as_deref(),
            request.base.as_deref(),
        )
        .await?;
    let store: Arc<dyn ReviewStorePort> = Arc::new(
        build_store(
            &worktree_snapshot.worktree,
            &worktree_snapshot.git_common_dir,
        )
        .await?,
    );
    let record = store
        .load(&worktree_snapshot.worktree, &worktree_snapshot.branch)
        .await?;
    let (initial_snapshot, record, record_changed) = tokio::task::spawn_blocking(move || {
        let initial = snapshot::build_review_snapshot(SnapshotId::new(1), worktree_snapshot);
        let mut updated_record = record;
        let orders_changed = watch::sync_section_orders(&mut updated_record, &initial);
        let orphans_changed =
            comments::recompute_orphaned_comments_for_snapshot(&mut updated_record, &initial);
        (initial, updated_record, orders_changed || orphans_changed)
    })
    .await
    .context("Failed to build initial review snapshot")?;
    if record_changed {
        let _ = store.save(&initial_snapshot.worktree, &record).await;
    }

    let session_token = crate::viewer::generate_session_token()?;
    let client = crate::viewer::renderer_client()?;
    let (shutdown_watch, shutdown_watch_rx) = tokio_watch::channel(false);
    let git_port: Arc<dyn GitPort> = git;
    let clock_port: Arc<dyn ClockPort> = Arc::new(clock);
    let state = Arc::new(ReviewAppState::new(
        git_port,
        store,
        clock_port,
        request.base,
        initial_snapshot,
        record,
        session_token.clone(),
        client,
        request.plantuml_server,
        shutdown_watch_rx.clone(),
    ));
    let watcher_task = tokio::spawn(watch::run_watcher(
        state.clone(),
        watch_config,
        shutdown_watch_rx,
    ));

    let listener = TcpListener::bind("127.0.0.1:0")
        .context("Could not start the loopback review workbench")?;
    let address = listener
        .local_addr()
        .context("Could not determine the loopback review workbench address")?;
    let server = axum::Server::from_tcp(listener)
        .context("Could not serve the loopback review workbench")?
        .serve(routes::router(state).into_make_service());
    let (shutdown_sender, shutdown_receiver) = oneshot::channel();
    let server_task = tokio::spawn(async move {
        server
            .with_graceful_shutdown(async move {
                let _ = shutdown_receiver.await;
            })
            .await
            .context("The loopback review workbench stopped unexpectedly")
    });

    Ok(ReviewSession {
        view_url: format!("http://{address}/?token={session_token}"),
        server_task,
        watcher_task,
        shutdown_sender: Some(shutdown_sender),
        shutdown_watch,
    })
}

#[cfg(test)]
mod tests {
    use std::{
        collections::HashSet,
        fs,
        future::Future,
        path::{Path, PathBuf},
        pin::Pin,
        sync::Arc,
        time::Duration,
    };

    use futures_util::StreamExt;
    use reqwest::StatusCode;

    use super::{
        routes::constant_time_eq,
        start_review_session_with,
        types::{BranchKey, ChangedFile, CommitSha, FileStatus, ReviewRecord, WorktreeRoot},
        ClockPort, GitPort, ReviewLaunchRequest, ReviewStorePort, WatchConfig, WorktreeIdentity,
        WorktreeSnapshot, SHUTDOWN_DRAIN_TIMEOUT,
    };
    use crate::review::{format_rfc3339_utc, git::GitError, store::StoreError};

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

    struct FakeStore;

    impl ReviewStorePort for FakeStore {
        fn load<'a>(
            &'a self,
            worktree: &'a WorktreeRoot,
            branch: &'a BranchKey,
        ) -> Pin<Box<dyn Future<Output = Result<ReviewRecord, StoreError>> + Send + 'a>> {
            let record = ReviewRecord::new(worktree, branch.clone());
            Box::pin(async move { Ok(record) })
        }

        fn save<'a>(
            &'a self,
            _worktree: &'a WorktreeRoot,
            _record: &'a ReviewRecord,
        ) -> Pin<Box<dyn Future<Output = Result<(), StoreError>> + Send + 'a>> {
            Box::pin(async move { Ok(()) })
        }
    }

    struct FixedClock;

    impl ClockPort for FixedClock {
        fn now_rfc3339(&self) -> String {
            "2026-12-26T00:00:00Z".to_owned()
        }
    }

    #[test]
    fn format_rfc3339_utc_then_formats_epoch_leap_day_and_modern_dates() {
        assert_eq!(format_rfc3339_utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(format_rfc3339_utc(1_709_251_199), "2024-02-29T23:59:59Z");
        assert_eq!(format_rfc3339_utc(1_798_243_200), "2026-12-26T00:00:00Z");
    }

    #[test]
    fn system_clock_now_rfc3339_then_matches_utc_timestamp_format() {
        let timestamp = super::SystemClock.now_rfc3339();
        let bytes = timestamp.as_bytes();
        assert_eq!(bytes.len(), 20);
        assert_eq!(bytes[4], b'-');
        assert_eq!(bytes[7], b'-');
        assert_eq!(bytes[10], b'T');
        assert_eq!(bytes[13], b':');
        assert_eq!(bytes[16], b':');
        assert_eq!(bytes[19], b'Z');
        for index in [0, 1, 2, 3, 5, 6, 8, 9, 11, 12, 14, 15, 17, 18] {
            assert!(bytes[index].is_ascii_digit());
        }
    }

    #[test]
    fn constant_time_eq_then_matches_identical_slices_only() {
        assert!(constant_time_eq(b"abcdef", b"abcdef"));
        assert!(!constant_time_eq(b"abcdef", b"abcdeg"));
        assert!(!constant_time_eq(b"abcdef", b"abcde"));
    }

    #[tokio::test]
    async fn review_session_then_requires_token_sets_headers_and_serves_workbench() {
        let dir = std::env::temp_dir().join(format!("lens-review-session-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("docs")).expect("docs dir should be creatable");
        fs::write(dir.join("docs/spec.md"), "# Review Spec\n")
            .expect("spec fixture should be writable");
        let worktree = WorktreeRoot::new(dir.clone()).expect("temp dir should resolve");
        let snapshot = WorktreeSnapshot {
            worktree: worktree.clone(),
            git_common_dir: PathBuf::from("/tmp/fake-git-common"),
            branch: BranchKey::named("refs/heads/main").expect("branch ref should be valid"),
            base: "origin/main".to_owned(),
            head_sha: CommitSha::new("a".repeat(40)).expect("sha should be valid"),
            tracked_paths: HashSet::from(["docs/spec.md".to_owned()]),
            visible_untracked_paths: HashSet::new(),
            changed_files: vec![ChangedFile {
                path: "docs/spec.md".to_owned(),
                status: FileStatus::Modified,
            }],
        };
        let session = start_review_session_with(
            ReviewLaunchRequest {
                invocation_directory: worktree.as_path().to_path_buf(),
                path: None,
                base: None,
                plantuml_server: "http://127.0.0.1:8080".to_owned(),
                state_dir_override: None,
                xdg_state_home: None,
            },
            Arc::new(FakeGit { snapshot }),
            |_, _| async { Ok(FakeStore) },
            FixedClock,
            WatchConfig::default(),
        )
        .await
        .expect("review session should start");

        let (origin, query) = session
            .view_url()
            .split_once("/?")
            .expect("url should include query token");
        let token = query
            .strip_prefix("token=")
            .expect("query should carry token");

        let missing = reqwest::get(format!("{origin}/"))
            .await
            .expect("unauthenticated request should complete");
        assert_eq!(missing.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(
            missing
                .headers()
                .get("content-security-policy")
                .and_then(|v| v.to_str().ok()),
            Some(crate::viewer::content_security_policy())
        );
        assert_eq!(
            missing
                .headers()
                .get("referrer-policy")
                .and_then(|v| v.to_str().ok()),
            Some("no-referrer")
        );
        assert_eq!(
            missing
                .headers()
                .get("cache-control")
                .and_then(|v| v.to_str().ok()),
            Some("no-store")
        );

        let wrong = reqwest::get(format!("{origin}/?token=wrong"))
            .await
            .expect("invalid token request should complete");
        assert_eq!(wrong.status(), StatusCode::UNAUTHORIZED);

        let client = reqwest::Client::new();
        let shell = client
            .get(format!("{origin}/"))
            .header("X-Lens-Token", token)
            .send()
            .await
            .expect("workbench shell request should complete");
        assert_eq!(shell.status(), StatusCode::OK);
        assert_eq!(
            shell
                .headers()
                .get("content-security-policy")
                .and_then(|v| v.to_str().ok()),
            Some(crate::viewer::content_security_policy())
        );
        let shell_html = shell.text().await.expect("shell body should be readable");
        assert!(shell_html.contains("<!doctype html>"));
        assert!(shell_html.contains(&format!("/review.js?token={token}")));
        assert!(shell_html.contains(&format!("/review.css?token={token}")));

        let files = client
            .get(format!("{origin}/review/files"))
            .header("X-Lens-Token", token)
            .send()
            .await
            .expect("files request should complete");
        assert_eq!(files.status(), StatusCode::OK);
        let files_text = files.text().await.expect("files body should be readable");
        let files_json: serde_json::Value =
            serde_json::from_str(&files_text).expect("files should be JSON");
        assert_eq!(files_json["branch"], "refs/heads/main");
        assert_eq!(files_json["base"], "origin/main");
        assert_eq!(files_json["head_sha"], "a".repeat(40));
        assert_eq!(files_json["snapshot_id"], 1);
        assert_eq!(files_json["specs_and_docs"][0]["path"], "docs/spec.md");

        let view = client
            .get(format!("{origin}/review/view/docs/spec.md?format=json"))
            .header("X-Lens-Token", token)
            .send()
            .await
            .expect("view request should complete");
        assert_eq!(view.status(), StatusCode::OK);
        let view_text = view.text().await.expect("view body should be readable");
        let view_json: serde_json::Value =
            serde_json::from_str(&view_text).expect("view should be JSON");
        assert_eq!(view_json["kind"], "markdown");
        assert!(view_json["html"].as_str().unwrap().contains("Review Spec"));

        let watch_rx = session.shutdown_watch.subscribe();
        session.stop().await;
        assert!(*watch_rx.borrow());
        let _ = fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn stopping_review_session_then_closes_open_sse_stream_within_drain_timeout() {
        let dir = std::env::temp_dir().join(format!("lens-review-sse-stop-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("temp dir should be creatable");
        let worktree = WorktreeRoot::new(dir.clone()).expect("temp dir should resolve");
        let snapshot = WorktreeSnapshot {
            worktree: worktree.clone(),
            git_common_dir: PathBuf::from("/tmp/fake-git-common"),
            branch: BranchKey::named("refs/heads/main").expect("branch ref should be valid"),
            base: "origin/main".to_owned(),
            head_sha: CommitSha::new("a".repeat(40)).expect("sha should be valid"),
            tracked_paths: HashSet::new(),
            visible_untracked_paths: HashSet::new(),
            changed_files: Vec::new(),
        };
        let session = start_review_session_with(
            ReviewLaunchRequest {
                invocation_directory: worktree.as_path().to_path_buf(),
                path: None,
                base: None,
                plantuml_server: "http://127.0.0.1:8080".to_owned(),
                state_dir_override: None,
                xdg_state_home: None,
            },
            Arc::new(FakeGit { snapshot }),
            |_, _| async { Ok(FakeStore) },
            FixedClock,
            WatchConfig {
                poll_interval: Duration::from_secs(60),
                coalesce_window: Duration::from_millis(20),
                max_coalesce_delay: Duration::from_millis(100),
            },
        )
        .await
        .expect("review session should start");

        let (origin, query) = session
            .view_url()
            .split_once("/?")
            .expect("url should include query token");
        let token = query
            .strip_prefix("token=")
            .expect("query should carry token");

        let client = reqwest::Client::new();
        let sse_res = client
            .get(format!("{origin}/review/events?token={token}"))
            .send()
            .await
            .expect("sse request should succeed");
        assert_eq!(sse_res.status(), StatusCode::OK);
        let mut stream = sse_res.bytes_stream();

        let started = std::time::Instant::now();
        session.stop().await;
        assert!(started.elapsed() <= SHUTDOWN_DRAIN_TIMEOUT);

        let next = tokio::time::timeout(SHUTDOWN_DRAIN_TIMEOUT, stream.next())
            .await
            .expect("sse stream should close within drain timeout");
        assert!(next.is_none());
        let _ = fs::remove_dir_all(dir);
    }
}
