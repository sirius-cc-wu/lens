use std::{
    collections::{HashMap, HashSet},
    path::Path,
    sync::{Arc, RwLock},
};

use axum::{
    extract::{OriginalUri, Path as AxumPath, State},
    http::{header, HeaderValue, Request, StatusCode, Uri},
    middleware::{self, Next},
    response::{Html, IntoResponse, Response},
    routing::get,
    Json, Router,
};
use percent_encoding::percent_decode_str;
use reqwest::Client;
use serde::Serialize;

use super::{
    containment::{self, ContainedFileResolution},
    page::{self, PreloadedView},
    types::{BranchKey, ChangedFile, CommitSha, FileStatus, SnapshotId, WorktreeRoot},
    WorktreeSnapshot,
};
use crate::{
    markdown::Diagram,
    source_link::has_valid_percent_encoding,
    target::document_kind,
    viewer::{
        content_security_policy, embedded_asset, katex_script, katex_stylesheet, mermaid_script,
        request_diagram,
    },
};

const TOKEN_HEADER: &str = "x-lens-token";
const REVIEW_SCRIPT: &str = include_str!("../viewer/assets/review.js");
const REVIEW_STYLESHEET: &str = include_str!("../viewer/assets/review.css");

pub(crate) struct ReviewAppState {
    pub(super) session_token: String,
    worktree: WorktreeRoot,
    pub(super) branch: BranchKey,
    pub(super) base: String,
    pub(super) head_sha: CommitSha,
    pub(super) snapshot_id: SnapshotId,
    tracked_paths: HashSet<String>,
    visible_untracked_paths: HashSet<String>,
    changed_files: Vec<ChangedFile>,
    changed_lookup: HashMap<String, FileStatus>,
    deleted_paths: HashSet<String>,
    diagram_sources: RwLock<HashMap<String, Diagram>>,
    client: Client,
    plantuml_server: String,
}

impl ReviewAppState {
    pub(crate) fn new(
        snapshot: WorktreeSnapshot,
        snapshot_id: SnapshotId,
        session_token: String,
        client: Client,
        plantuml_server: String,
    ) -> Self {
        let mut changed_lookup = HashMap::with_capacity(snapshot.changed_files.len());
        let mut deleted_paths = HashSet::new();
        for file in &snapshot.changed_files {
            if matches!(file.status, FileStatus::Deleted) {
                deleted_paths.insert(file.path.clone());
            }
            changed_lookup.insert(file.path.clone(), file.status.clone());
        }
        Self {
            session_token,
            worktree: snapshot.worktree,
            branch: snapshot.branch,
            base: snapshot.base,
            head_sha: snapshot.head_sha,
            snapshot_id,
            tracked_paths: snapshot.tracked_paths,
            visible_untracked_paths: snapshot.visible_untracked_paths,
            changed_files: snapshot.changed_files,
            changed_lookup,
            deleted_paths,
            diagram_sources: RwLock::new(HashMap::new()),
            client,
            plantuml_server: crate::plantuml::server_from_value(Some(&plantuml_server)),
        }
    }

    pub(super) fn is_authorized_link(&self, relative_path: &str) -> bool {
        containment::is_path_allowed(
            relative_path,
            &self.tracked_paths,
            &self.visible_untracked_paths,
        ) || self.deleted_paths.contains(relative_path)
    }

    pub(super) fn store_diagram(&self, key: String, diagram: Diagram) {
        self.diagram_sources
            .write()
            .expect("review diagram store lock should not poison")
            .insert(key, diagram);
    }

    fn diagram(&self, key: &str) -> Option<Diagram> {
        self.diagram_sources
            .read()
            .expect("review diagram store lock should not poison")
            .get(key)
            .cloned()
    }
}

#[derive(Clone, Debug, Serialize)]
struct FileEntryWire {
    path: String,
    status: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    old_path: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
struct FilesResponse {
    base: String,
    branch: String,
    head_sha: String,
    short_head: String,
    snapshot_id: u64,
    branch_frozen: bool,
    specs_and_docs: Vec<FileEntryWire>,
    code_and_tests: Vec<FileEntryWire>,
}

#[derive(Clone, Debug, Serialize)]
struct FileViewResponse {
    path: String,
    kind: &'static str,
    status: Option<&'static str>,
    old_path: Option<String>,
    snapshot_id: u64,
    line_count: Option<usize>,
    byte_size: Option<u64>,
    html: String,
}

#[derive(Clone, Debug, Serialize)]
struct ErrorResponse {
    error: &'static str,
    message: String,
}

pub(crate) fn router(state: Arc<ReviewAppState>) -> Router {
    Router::new()
        .route("/", get(workbench_shell))
        .route("/review/files", get(list_files))
        .route("/review/view/*path", get(file_view))
        .route("/review/diagrams/:snapshot_id/:diagram_key", get(diagram))
        .route("/review.js", get(review_script))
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

fn query_param<'a>(uri: &'a Uri, name: &str) -> Option<&'a str> {
    uri.query().and_then(|query| {
        query.split('&').find_map(|param| {
            let mut parts = param.splitn(2, '=');
            match (parts.next(), parts.next()) {
                (Some(key), Some(value)) if key == name => Some(value),
                _ => None,
            }
        })
    })
}

fn normalize_view_path(uri: &Uri) -> Option<String> {
    let raw = uri.path().strip_prefix("/review/view/")?;
    if !has_valid_percent_encoding(raw) {
        return None;
    }
    let decoded = percent_decode_str(raw).decode_utf8().ok()?.into_owned();
    containment::validate_relative_path(&decoded)?;
    Some(decoded)
}

fn snapshot_mismatch_response(
    state: &ReviewAppState,
    uri: &Uri,
    wants_json: bool,
) -> Option<Response> {
    let raw = query_param(uri, "snapshot_id")?;
    if raw.parse::<u64>().ok() == Some(state.snapshot_id.get()) {
        return None;
    }
    let message = format!(
        "Requested snapshot_id '{raw}' does not match active snapshot {}.",
        state.snapshot_id.get()
    );
    if wants_json {
        Some(conflict_response("snapshot_mismatch", message))
    } else {
        Some(page::conflict_html(state, &message))
    }
}

fn conflict_response(error: &'static str, message: String) -> Response {
    (StatusCode::CONFLICT, Json(ErrorResponse { error, message })).into_response()
}

fn status_fields(status: &FileStatus) -> (&'static str, Option<String>) {
    match status {
        FileStatus::Added => ("added", None),
        FileStatus::Modified => ("modified", None),
        FileStatus::Deleted => ("deleted", None),
        FileStatus::Renamed { old_path } => ("renamed", Some(old_path.clone())),
    }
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

fn build_files_response(state: &ReviewAppState) -> FilesResponse {
    let mut docs_entries = Vec::new();
    let mut code_entries = Vec::new();
    for file in &state.changed_files {
        let (status, old_path) = status_fields(&file.status);
        let entry = FileEntryWire {
            path: file.path.clone(),
            status,
            old_path,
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
    FilesResponse {
        base: state.base.clone(),
        branch: state.branch.to_string(),
        head_sha: state.head_sha.as_str().to_owned(),
        short_head: state.head_sha.short().to_owned(),
        snapshot_id: state.snapshot_id.get(),
        branch_frozen: false,
        specs_and_docs: docs_entries.into_iter().map(|(_, entry)| entry).collect(),
        code_and_tests: code_entries,
    }
}

async fn list_files(State(state): State<Arc<ReviewAppState>>) -> impl IntoResponse {
    Json(build_files_response(&state))
}

async fn workbench_shell(State(state): State<Arc<ReviewAppState>>) -> Response {
    Html(page::render_workbench_shell(&state, None)).into_response()
}

async fn file_view(
    State(state): State<Arc<ReviewAppState>>,
    OriginalUri(uri): OriginalUri,
) -> Response {
    let wants_json = query_param(&uri, "format") == Some("json");
    if let Some(response) = snapshot_mismatch_response(&state, &uri, wants_json) {
        return response;
    }
    let Some(relative_path) = normalize_view_path(&uri) else {
        return view_not_found(&state, wants_json);
    };

    let rendered = if state.deleted_paths.contains(&relative_path) {
        Some(page::deleted_notice_view())
    } else {
        let state_clone = state.clone();
        let path_for_read = relative_path.clone();
        tokio::task::spawn_blocking(move || {
            let resolution = containment::open_and_read_contained(
                &state_clone.worktree,
                &path_for_read,
                &state_clone.tracked_paths,
                &state_clone.visible_untracked_paths,
            );
            match resolution {
                ContainedFileResolution::Text {
                    path,
                    content,
                    byte_size,
                    revision,
                } => Some(page::render_text_view(
                    &state_clone,
                    &path,
                    &content,
                    byte_size,
                    revision,
                )),
                ContainedFileResolution::Oversized {
                    byte_size,
                    max_allowed,
                    revision,
                    ..
                } => Some(page::oversized_notice_view(
                    byte_size,
                    max_allowed,
                    revision,
                )),
                ContainedFileResolution::Binary { revision, .. } => {
                    Some(page::binary_notice_view(revision))
                }
                ContainedFileResolution::NotFoundOrUnauthorized => None,
            }
        })
        .await
        .ok()
        .flatten()
    };

    let Some(rendered) = rendered else {
        return view_not_found(&state, wants_json);
    };

    let (status, old_path) = state
        .changed_lookup
        .get(&relative_path)
        .map(status_fields)
        .map(|(s, o)| (Some(s), o))
        .unwrap_or((None, None));

    if wants_json {
        return Json(FileViewResponse {
            path: relative_path,
            kind: rendered.kind,
            status,
            old_path,
            snapshot_id: state.snapshot_id.get(),
            line_count: rendered.line_count,
            byte_size: rendered.byte_size,
            html: rendered.html,
        })
        .into_response();
    }

    let payload = PreloadedView {
        path: &relative_path,
        status,
        old_path: old_path.as_deref(),
        rendered: &rendered,
    };
    Html(page::render_workbench_shell(&state, Some(payload))).into_response()
}

fn view_not_found(state: &ReviewAppState, wants_json: bool) -> Response {
    if wants_json {
        return (
            StatusCode::NOT_FOUND,
            Json(ErrorResponse {
                error: "not_found",
                message: "Requested file is not available in this review session.".to_owned(),
            }),
        )
            .into_response();
    }
    page::not_found_html(state)
}

async fn not_found_response(State(state): State<Arc<ReviewAppState>>) -> Response {
    page::not_found_html(&state)
}

async fn diagram(
    State(state): State<Arc<ReviewAppState>>,
    AxumPath((snapshot_id, key)): AxumPath<(String, String)>,
) -> Response {
    if snapshot_id.parse::<u64>().ok() != Some(state.snapshot_id.get()) {
        return conflict_response(
            "snapshot_mismatch",
            format!(
                "Requested snapshot_id '{snapshot_id}' does not match active snapshot {}.",
                state.snapshot_id.get()
            ),
        );
    }
    let Some(diagram) = state.diagram(&key) else {
        return (StatusCode::NOT_FOUND, "Diagram not found").into_response();
    };
    match request_diagram(&state.client, &state.plantuml_server, &diagram).await {
        Ok(svg) => (
            [(
                header::CONTENT_TYPE,
                HeaderValue::from_static("image/svg+xml"),
            )],
            svg,
        )
            .into_response(),
        Err(error) => {
            eprintln!("PlantUML rendering failed: {error}");
            (
                StatusCode::BAD_GATEWAY,
                "PlantUML rendering failed. See the source shown in the document.",
            )
                .into_response()
        }
    }
}

async fn review_script() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "text/javascript; charset=utf-8")],
        embedded_asset(REVIEW_SCRIPT),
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
        net::TcpListener,
        os::unix::{ffi::OsStrExt, fs::symlink, fs::PermissionsExt},
        path::PathBuf,
        sync::Arc,
    };

    use axum::{
        body::{Body, HttpBody},
        http::{header, Request, StatusCode},
        routing::get,
        Router,
    };
    use tower::ServiceExt;

    use super::{router, ReviewAppState};
    use crate::{
        review::{
            containment::MAX_REVIEW_FILE_BYTES,
            page::diagram_key,
            types::{BranchKey, ChangedFile, CommitSha, FileStatus, SnapshotId, WorktreeRoot},
            WorktreeSnapshot,
        },
        viewer::{content_security_policy, renderer_client},
    };

    const TEST_TOKEN: &str = "deadbeef01234567deadbeef01234567";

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

    fn build_router(snapshot: WorktreeSnapshot, plantuml_server: String) -> Router {
        router(Arc::new(ReviewAppState::new(
            snapshot,
            SnapshotId::new(1),
            TEST_TOKEN.to_owned(),
            renderer_client().unwrap(),
            plantuml_server,
        )))
    }

    fn authed_get(uri: &str) -> Request<Body> {
        let sep = if uri.contains('?') { '&' } else { '?' };
        Request::builder()
            .uri(format!("{uri}{sep}token={TEST_TOKEN}"))
            .body(Body::empty())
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

    async fn mock_plantuml_server(server: Router) -> String {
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
        let ok_server = mock_plantuml_server(Router::new().route(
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
        assert!(
            wrong_view_html.contains("snapshot_id &#x27;2&#x27; does not match active snapshot 1.")
        );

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
        assert!(wrong_json["message"]
            .as_str()
            .unwrap()
            .contains("snapshot_id '999' does not match active snapshot 1."));

        let fail_server = mock_plantuml_server(Router::new().route(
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
}
