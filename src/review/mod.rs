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
use axum::{
    extract::State,
    http::{header, HeaderValue, Request, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::get,
    Json, Router,
};
use serde::Serialize;
use tokio::{
    sync::{oneshot, watch},
    task::JoinHandle,
};

pub(crate) mod containment;
pub(crate) mod git;
pub(crate) mod store;
pub(crate) mod types;

use git::{GitCliAdapter, GitError};
use store::{resolve_state_dir, AtomicJsonReviewStore, StoreError};
use types::{BranchKey, ChangedFile, CommitSha, ReviewRecord, WorktreeRoot};

pub(crate) const SHUTDOWN_DRAIN_TIMEOUT: Duration = Duration::from_millis(1000);
const TOKEN_HEADER: &str = "x-lens-token";

#[derive(Clone, Debug)]
pub(crate) struct WorktreeSnapshot {
    pub(crate) worktree: WorktreeRoot,
    pub(crate) git_common_dir: PathBuf,
    pub(crate) branch: BranchKey,
    pub(crate) base: String,
    pub(crate) head_sha: CommitSha,
    #[allow(dead_code)] // Scaffolding: consumed in Slice 2 (PR #26)
    pub(crate) tracked_paths: HashSet<String>,
    #[allow(dead_code)] // Scaffolding: consumed in Slice 2 (PR #26)
    pub(crate) visible_untracked_paths: HashSet<String>,
    pub(crate) changed_files: Vec<ChangedFile>,
}

pub(crate) trait GitPort: Send + Sync {
    fn inspect_worktree<'a>(
        &'a self,
        invocation_directory: &'a Path,
        target: Option<&'a Path>,
        explicit_base: Option<&'a str>,
    ) -> Pin<Box<dyn Future<Output = Result<WorktreeSnapshot, GitError>> + Send + 'a>>;
}

pub(crate) trait ReviewStorePort: Send + Sync {
    fn load<'a>(
        &'a self,
        worktree: &'a WorktreeRoot,
        branch: &'a BranchKey,
    ) -> Pin<Box<dyn Future<Output = Result<ReviewRecord, StoreError>> + Send + 'a>>;

    #[allow(dead_code)] // Scaffolding: consumed in Slice 2 (PR #26)
    fn save<'a>(
        &'a self,
        worktree: &'a WorktreeRoot,
        record: &'a ReviewRecord,
    ) -> Pin<Box<dyn Future<Output = Result<(), StoreError>> + Send + 'a>>;
}

#[allow(dead_code)] // Scaffolding: consumed in Slice 3 (PR #26)
pub(crate) trait ClockPort: Send + Sync {
    fn now_rfc3339(&self) -> String;
}

#[allow(dead_code)] // Scaffolding: consumed in Slice 3 (PR #26)
pub(crate) struct SystemClock;

impl ClockPort for SystemClock {
    fn now_rfc3339(&self) -> String {
        let elapsed = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        format_rfc3339_utc(elapsed.as_secs())
    }
}

#[allow(dead_code)] // Scaffolding: consumed in Slice 3 (PR #26)
pub(crate) fn format_rfc3339_utc(unix_seconds: u64) -> String {
    let days = (unix_seconds / 86_400) as i64;
    let seconds_of_day = unix_seconds % 86_400;
    let hour = seconds_of_day / 3_600;
    let minute = (seconds_of_day % 3_600) / 60;
    let second = seconds_of_day % 60;
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

#[allow(dead_code)] // Scaffolding: consumed in Slice 3 (PR #26)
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
    #[allow(dead_code)] // Scaffolding: consumed in Slice 2 (PR #26)
    pub(crate) plantuml_server: String,
    pub(crate) state_dir_override: Option<PathBuf>,
    pub(crate) xdg_state_home: Option<PathBuf>,
}

pub(crate) struct ReviewSession {
    view_url: String,
    server_task: JoinHandle<Result<()>>,
    shutdown_sender: Option<oneshot::Sender<()>>,
    shutdown_watch: watch::Sender<bool>,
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
        let _ = tokio::time::timeout(SHUTDOWN_DRAIN_TIMEOUT, &mut self.server_task).await;
    }
}

impl Drop for ReviewSession {
    fn drop(&mut self) {
        self.shutdown_watch.send_replace(true);
        self.server_task.abort();
    }
}

#[derive(Clone, Serialize)]
struct ReadinessStatus {
    worktree: String,
    branch: String,
    base: String,
    head_sha: String,
    changed_file_count: usize,
}

struct ReviewAuthState {
    session_token: String,
    status: ReadinessStatus,
}

pub(crate) async fn start_review_session(request: ReviewLaunchRequest) -> Result<ReviewSession> {
    let git = GitCliAdapter;
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let invocation_directory = request.invocation_directory.clone();
    let state_dir_override = request.state_dir_override.clone();
    let xdg_state_home = request.xdg_state_home.clone();
    start_review_session_with(
        request,
        &git,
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
    )
    .await
}

pub(crate) async fn start_review_session_with<G, S, F, Fut, C>(
    request: ReviewLaunchRequest,
    git: &G,
    build_store: F,
    _clock: C,
) -> Result<ReviewSession>
where
    G: GitPort,
    S: ReviewStorePort,
    F: FnOnce(&WorktreeRoot, &Path) -> Fut,
    Fut: Future<Output = Result<S, StoreError>>,
    C: ClockPort,
{
    let snapshot = git
        .inspect_worktree(
            &request.invocation_directory,
            request.path.as_deref(),
            request.base.as_deref(),
        )
        .await?;
    let store = build_store(&snapshot.worktree, &snapshot.git_common_dir).await?;
    let _ = store.load(&snapshot.worktree, &snapshot.branch).await?;
    let session_token = crate::viewer::generate_session_token()?;
    let state = Arc::new(ReviewAuthState {
        session_token: session_token.clone(),
        status: ReadinessStatus {
            worktree: snapshot.worktree.to_string(),
            branch: snapshot.branch.to_string(),
            base: snapshot.base,
            head_sha: snapshot.head_sha.as_str().to_owned(),
            changed_file_count: snapshot.changed_files.len(),
        },
    });
    let (shutdown_watch, _shutdown_watch_rx) = watch::channel(false);
    let listener = TcpListener::bind("127.0.0.1:0")
        .context("Could not start the loopback review workbench")?;
    let address = listener
        .local_addr()
        .context("Could not determine the loopback review workbench address")?;
    let server = axum::Server::from_tcp(listener)
        .context("Could not serve the loopback review workbench")?
        .serve(readiness_router(state).into_make_service());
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
        shutdown_sender: Some(shutdown_sender),
        shutdown_watch,
    })
}

fn readiness_router(state: Arc<ReviewAuthState>) -> Router {
    Router::new()
        .route("/", get(readiness_status))
        .layer(middleware::from_fn_with_state(
            state.clone(),
            review_auth_middleware,
        ))
        .with_state(state)
}

async fn review_auth_middleware<B>(
    State(state): State<Arc<ReviewAuthState>>,
    request: Request<B>,
    next: Next<B>,
) -> Response {
    let provided = request
        .headers()
        .get(TOKEN_HEADER)
        .and_then(|value| value.to_str().ok())
        .or_else(|| {
            request.uri().query().and_then(|query| {
                query.split('&').find_map(|param| {
                    let mut parts = param.splitn(2, '=');
                    match (parts.next(), parts.next()) {
                        (Some("token"), Some(value)) => Some(value),
                        _ => None,
                    }
                })
            })
        });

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

async fn readiness_status(State(state): State<Arc<ReviewAuthState>>) -> impl IntoResponse {
    Json(state.status.clone())
}

fn apply_security_headers(response: &mut Response) {
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(crate::viewer::content_security_policy()),
    );
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
}

fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&a, &b) in left.iter().zip(right.iter()) {
        diff |= a ^ b;
    }
    diff == 0
}

#[cfg(test)]
mod tests {
    use std::{
        collections::HashSet,
        future::Future,
        path::{Path, PathBuf},
        pin::Pin,
    };

    use reqwest::StatusCode;

    use super::{
        constant_time_eq, format_rfc3339_utc, start_review_session_with,
        types::{BranchKey, ChangedFile, CommitSha, FileStatus, ReviewRecord, WorktreeRoot},
        ClockPort, GitPort, ReviewLaunchRequest, ReviewStorePort, WorktreeSnapshot,
    };
    use crate::review::{git::GitError, store::StoreError};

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
    async fn review_session_then_requires_token_sets_headers_and_returns_readiness_json() {
        let worktree = WorktreeRoot::new(std::env::temp_dir()).expect("temp dir should resolve");
        let snapshot = WorktreeSnapshot {
            worktree: worktree.clone(),
            git_common_dir: PathBuf::from("/tmp/fake-git-common"),
            branch: BranchKey::named("refs/heads/main").expect("branch ref should be valid"),
            base: "origin/main".to_owned(),
            head_sha: CommitSha::new("a".repeat(40)).expect("sha should be valid"),
            tracked_paths: HashSet::new(),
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
            &FakeGit { snapshot },
            |_, _| async { Ok(FakeStore) },
            FixedClock,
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
        assert_eq!(
            wrong
                .headers()
                .get("content-security-policy")
                .and_then(|v| v.to_str().ok()),
            Some(crate::viewer::content_security_policy())
        );

        let by_header = reqwest::Client::new()
            .get(format!("{origin}/"))
            .header("X-Lens-Token", token)
            .send()
            .await
            .expect("header-authenticated request should complete");
        assert_eq!(by_header.status(), StatusCode::OK);
        assert_eq!(
            by_header
                .headers()
                .get("content-security-policy")
                .and_then(|v| v.to_str().ok()),
            Some(crate::viewer::content_security_policy())
        );
        let text = by_header.text().await.expect("body should be readable");
        let body: serde_json::Value = serde_json::from_str(&text).expect("body should be JSON");
        assert_eq!(body["branch"], "refs/heads/main");
        assert_eq!(body["base"], "origin/main");
        assert_eq!(body["head_sha"], "a".repeat(40));
        assert_eq!(body["changed_file_count"], 1);

        let watch_rx = session.shutdown_watch.subscribe();
        session.stop().await;
        assert!(*watch_rx.borrow());
    }
}
