use std::{
    collections::{HashMap, HashSet},
    fmt::Write as _,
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
use sha2::{Digest, Sha256};

use super::{
    containment::{self, ContainedFileResolution, MAX_REVIEW_FILE_BYTES},
    types::{BranchKey, ChangedFile, CommitSha, FileStatus, SnapshotId, WorktreeRoot},
    WorktreeSnapshot,
};
use crate::{
    markdown::{
        escape_html, escape_html_into, render_review_markdown, render_review_standalone_plantuml,
        Diagram,
    },
    source_link::has_valid_percent_encoding,
    viewer::{
        content_security_policy, format_oversized_notice_message, inject_capability, katex_script,
        katex_stylesheet, mermaid_script, request_diagram,
    },
};

const TOKEN_HEADER: &str = "x-lens-token";
const REVIEW_SCRIPT: &str = include_str!("../viewer/assets/review.js");
const REVIEW_STYLESHEET: &str = include_str!("../viewer/assets/review.css");

pub(crate) struct ReviewAppState {
    session_token: String,
    worktree: WorktreeRoot,
    branch: BranchKey,
    base: String,
    head_sha: CommitSha,
    snapshot_id: SnapshotId,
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

    fn is_authorized_link(&self, relative_path: &str) -> bool {
        containment::is_path_allowed(
            relative_path,
            &self.tracked_paths,
            &self.visible_untracked_paths,
        ) || self.deleted_paths.contains(relative_path)
    }

    fn store_diagram(&self, key: String, diagram: Diagram) {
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

struct RenderedFileView {
    kind: &'static str,
    line_count: Option<usize>,
    byte_size: Option<u64>,
    revision: Option<String>,
    html: String,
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

fn snapshot_mismatch_response(uri: &Uri, active: SnapshotId) -> Option<Response> {
    let raw = query_param(uri, "snapshot_id")?;
    if raw.parse::<u64>().ok() == Some(active.get()) {
        return None;
    }
    Some(conflict_response(
        "snapshot_mismatch",
        format!(
            "Requested snapshot_id '{raw}' does not match active snapshot {}.",
            active.get()
        ),
    ))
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
    } else if is_markdown_path(path) || is_plantuml_path(path) {
        Some(4)
    } else {
        None
    }
}

fn is_markdown_path(path: &str) -> bool {
    Path::new(path)
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("md") || ext.eq_ignore_ascii_case("markdown"))
}

fn is_plantuml_path(path: &str) -> bool {
    Path::new(path)
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("puml"))
}

pub(crate) fn diagram_key(path: &str, index: usize) -> String {
    let mut hasher = Sha256::new();
    hasher.update(path.as_bytes());
    hasher.update([0u8]);
    hasher.update(index.to_string().as_bytes());
    format!("{:x}", hasher.finalize())[..16].to_owned()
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
    Html(render_workbench_shell(&state, None)).into_response()
}

async fn file_view(
    State(state): State<Arc<ReviewAppState>>,
    OriginalUri(uri): OriginalUri,
) -> Response {
    if let Some(response) = snapshot_mismatch_response(&uri, state.snapshot_id) {
        return response;
    }
    let wants_json = query_param(&uri, "format") == Some("json");
    let Some(relative_path) = normalize_view_path(&uri) else {
        return view_not_found(&state, wants_json);
    };

    let rendered = if state.deleted_paths.contains(&relative_path) {
        Some(render_notice_view(
            "deleted",
            "File deleted",
            "This changed file was deleted in the current working tree.",
            None,
        ))
    } else {
        let state_clone = state.clone();
        let path_for_read = relative_path.clone();
        let resolution = tokio::task::spawn_blocking(move || {
            containment::open_and_read_contained(
                &state_clone.worktree,
                &path_for_read,
                &state_clone.tracked_paths,
                &state_clone.visible_untracked_paths,
            )
        })
        .await;
        match resolution {
            Ok(ContainedFileResolution::Text {
                path,
                content,
                byte_size,
                revision,
            }) => Some(render_text_view(
                &state, &path, &content, byte_size, revision,
            )),
            Ok(ContainedFileResolution::Oversized {
                byte_size,
                max_allowed,
                revision,
                ..
            }) => {
                let message = format_oversized_notice_message(byte_size, max_allowed);
                Some(render_notice_view(
                    "oversized",
                    "File too large to display",
                    &message,
                    Some(revision),
                ))
            }
            Ok(ContainedFileResolution::Binary { revision, .. }) => Some(render_notice_view(
                "binary",
                "Binary file",
                "Binary file cannot be displayed as text.",
                Some(revision),
            )),
            Ok(ContainedFileResolution::NotFoundOrUnauthorized) | Err(_) => None,
        }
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
    Html(render_workbench_shell(&state, Some(payload))).into_response()
}

fn render_text_view(
    state: &ReviewAppState,
    path: &str,
    content: &str,
    byte_size: u64,
    revision: String,
) -> RenderedFileView {
    let diagram_prefix = format!("/review/diagrams/{}", state.snapshot_id.get());
    let line_count = content.lines().count();
    if is_markdown_path(path) {
        let rendered = render_review_markdown(
            content,
            path,
            state.snapshot_id.get(),
            &diagram_prefix,
            |idx| diagram_key(path, idx),
            |candidate| state.is_authorized_link(candidate),
        );
        for (idx, diagram) in rendered.diagrams.into_iter().enumerate() {
            state.store_diagram(diagram_key(path, idx), diagram);
        }
        return RenderedFileView {
            kind: "markdown",
            line_count: Some(line_count),
            byte_size: Some(byte_size),
            revision: Some(revision),
            html: inject_capability(&rendered.html, &state.session_token),
        };
    }
    if is_plantuml_path(path) {
        let key = diagram_key(path, 0);
        let rendered = render_review_standalone_plantuml(&diagram_prefix, &key, content);
        if let Some(diagram) = rendered.diagrams.into_iter().next() {
            state.store_diagram(key, diagram);
        }
        let visual_html = inject_capability(&rendered.html, &state.session_token);
        let source_html = render_source_table(content);
        let html = format!(
            r#"<div class="puml-view" data-puml-view><div class="puml-toggle" role="tablist" aria-label="PlantUML view mode"><button type="button" class="puml-tab is-active" data-puml-tab="visual" role="tab" aria-selected="true">Diagram</button><button type="button" class="puml-tab" data-puml-tab="source" role="tab" aria-selected="false">Source</button></div><div class="puml-panel" data-puml-panel="visual">{visual_html}</div><div class="puml-panel" data-puml-panel="source" hidden>{source_html}</div></div>"#
        );
        return RenderedFileView {
            kind: "plantuml",
            line_count: Some(line_count),
            byte_size: Some(byte_size),
            revision: Some(revision),
            html,
        };
    }
    RenderedFileView {
        kind: "source",
        line_count: Some(line_count),
        byte_size: Some(byte_size),
        revision: Some(revision),
        html: render_source_table(content),
    }
}

fn render_notice_view(
    kind: &'static str,
    heading: &str,
    message: &str,
    revision: Option<String>,
) -> RenderedFileView {
    let html = format!(
        r#"<div class="review-notice" data-notice-kind="{kind}"><h2>{}</h2><p>{}</p></div>"#,
        escape_html(heading),
        escape_html(message),
    );
    RenderedFileView {
        kind,
        line_count: None,
        byte_size: None,
        revision,
        html,
    }
}

fn render_source_table(content: &str) -> String {
    let mut rows = String::with_capacity(content.len() + 256);
    for (index, line) in content.lines().enumerate() {
        let line_number = index + 1;
        write!(
            rows,
            r##"<tr id="L{line_number}" class="source-line"><td class="line-num"><a href="#L{line_number}">{line_number}</a></td><td class="line-code">"##,
        )
        .expect("writing source line markup to a string cannot fail");
        escape_html_into(line, &mut rows);
        rows.push_str("</td></tr>");
    }
    format!(
        r#"<div class="source-content"><table class="source-table"><tbody>{rows}</tbody></table></div>"#
    )
}

fn format_byte_size(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < MAX_REVIEW_FILE_BYTES / 2 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

struct PreloadedView<'a> {
    path: &'a str,
    status: Option<&'static str>,
    old_path: Option<&'a str>,
    rendered: &'a RenderedFileView,
}

fn render_workbench_shell(state: &ReviewAppState, preloaded: Option<PreloadedView<'_>>) -> String {
    let token = &state.session_token;
    let escaped_base = escape_html(&state.base);
    let escaped_branch = escape_html(&state.branch.to_string());
    let escaped_head = escape_html(state.head_sha.as_str());
    let escaped_short_head = escape_html(state.head_sha.short());
    let snapshot_id = state.snapshot_id.get();

    let (title, active_attrs, header_html, body_html) = match preloaded {
        Some(view) => {
            let escaped_path = escape_html(view.path);
            let status_html = render_status_badge(view.status, view.old_path);
            let meta_html = match (view.rendered.line_count, view.rendered.byte_size) {
                (Some(lines), Some(bytes)) => format!(
                    r#"<span class="review-file-meta">{lines} lines • {}</span>"#,
                    format_byte_size(bytes)
                ),
                _ => String::new(),
            };
            let revision_attr = view
                .rendered
                .revision
                .as_deref()
                .map(|rev| format!(r#" data-active-revision="{}""#, escape_html(rev)))
                .unwrap_or_default();
            let attrs = format!(
                r#" data-active-path="{escaped_path}" data-active-kind="{}"{revision_attr}"#,
                view.rendered.kind
            );
            let header = format!(
                r#"<div class="review-file-heading"><h1 id="review-file-title">{escaped_path}</h1>{status_html}</div><div id="review-file-meta-wrap">{meta_html}</div>"#
            );
            (
                format!("Lens Review: {escaped_path}"),
                attrs,
                header,
                view.rendered.html.clone(),
            )
        }
        None => (
            format!("Lens Review: {escaped_base}"),
            String::new(),
            r#"<div class="review-file-heading"><h1 id="review-file-title">Select a file to review</h1></div><div id="review-file-meta-wrap"></div>"#.to_owned(),
            format!(
                r#"<div class="review-empty">Select a changed file from the sidebar to inspect it relative to <code>{escaped_base}</code>.</div>"#
            ),
        ),
    };

    format!(
        r#"<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <meta name="referrer" content="no-referrer">
  <title>{title}</title>
  <link rel="stylesheet" href="/katex.css?token={token}">
  <link rel="stylesheet" href="/review.css?token={token}">
</head>
<body>
  <div class="review-shell" data-session-token="{token}" data-snapshot-id="{snapshot_id}" data-base="{escaped_base}" data-branch="{escaped_branch}" data-head-sha="{escaped_head}"{active_attrs}>
    <aside class="review-sidebar" aria-label="Changed files">
      <header class="review-sidebar-header">
        <p class="eyebrow">Lens Review</p>
        <p class="review-context-meta">
          <span class="review-branch" id="review-branch">{escaped_branch}</span>
          <span class="review-base">vs <code id="review-base">{escaped_base}</code></span>
          <code class="review-head" id="review-head">{escaped_short_head}</code>
        </p>
      </header>
      <nav id="review-sidebar-list" class="review-sidebar-list" aria-label="Changed files list"></nav>
    </aside>
    <main class="review-main">
      <header class="review-file-header" id="review-file-header">{header_html}</header>
      <article id="review-document" class="review-document">{body_html}</article>
    </main>
  </div>
  <script src="/katex.js?token={token}"></script>
  <script src="/mermaid.js?token={token}"></script>
  <script src="/review.js?token={token}"></script>
</body>
</html>"#
    )
}

fn render_status_badge(status: Option<&'static str>, old_path: Option<&str>) -> String {
    let Some(status) = status else {
        return String::new();
    };
    let escaped_status = escape_html(status);
    let old_path_html = match old_path {
        Some(old) => format!(
            r#" <span class="review-renamed-from">from {}</span>"#,
            escape_html(old)
        ),
        None => String::new(),
    };
    format!(
        r#"<span class="review-status review-status-{escaped_status}">{escaped_status}</span>{old_path_html}"#
    )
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
    not_found_html(state)
}

fn not_found_html(state: &ReviewAppState) -> Response {
    let rendered = render_notice_view(
        "not_found",
        "File unavailable",
        "The requested file is not available in this review session.",
        None,
    );
    (
        StatusCode::NOT_FOUND,
        Html(render_workbench_shell(
            state,
            Some(PreloadedView {
                path: "Unavailable",
                status: None,
                old_path: None,
                rendered: &rendered,
            }),
        )),
    )
        .into_response()
}

async fn not_found_response(State(state): State<Arc<ReviewAppState>>) -> Response {
    not_found_html(&state)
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

fn embedded_asset(asset: &'static str) -> &'static str {
    asset
        .strip_suffix("\r\n")
        .or_else(|| asset.strip_suffix('\n'))
        .unwrap_or(asset)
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

    use super::{diagram_key, router, ReviewAppState};
    use crate::{
        review::{
            containment::MAX_REVIEW_FILE_BYTES,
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
            .oneshot(authed_get("/review/view/docs/d.md?snapshot_id=2"))
            .await
            .unwrap();
        assert_eq!(wrong_view_snap.status(), StatusCode::CONFLICT);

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
