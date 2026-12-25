use std::{
    convert::Infallible,
    path::Path,
    sync::{Arc, RwLock},
    time::Duration,
};

use axum::{
    extract::{OriginalUri, Path as AxumPath, State},
    http::{header, HeaderValue, Request, StatusCode, Uri},
    middleware::{self, Next},
    response::{
        sse::{Event, KeepAlive, Sse},
        Html, IntoResponse, Response,
    },
    routing::{get, post},
    Json, Router,
};
use futures_util::{stream, Stream};
use percent_encoding::percent_decode_str;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use tokio::sync::{
    broadcast::{self, error::RecvError},
    watch as tokio_watch, Mutex as AsyncMutex,
};

use super::{
    containment,
    page::{self, PreloadedView, RenderedFileView, ShellContext},
    sections::{
        compute_section_counts, evaluate_section_statuses, EvaluatedSection, SectionCounts,
    },
    snapshot::{load_cached_file_entry, CachedFileEntry, ReviewSnapshot, SnapshotCache},
    types::{BranchKey, FileStatus, ReviewRecord, SnapshotId, WorktreeRoot},
    watch::{resync_sse_event, sync_section_orders, ReviewEvent, BROADCAST_CAPACITY},
    GitPort, ReviewStorePort,
};
use crate::{
    markdown::Diagram,
    source_link::has_valid_percent_encoding,
    target::{document_kind, DocumentKind},
    viewer::{
        content_security_policy, embedded_asset, katex_script, katex_stylesheet, mermaid_script,
        request_diagram,
    },
};

const TOKEN_HEADER: &str = "x-lens-token";
const SSE_KEEPALIVE_INTERVAL: Duration = Duration::from_secs(15);
const REVIEW_SCRIPT: &str = include_str!("../viewer/assets/review.js");
const REVIEW_STYLESHEET: &str = include_str!("../viewer/assets/review.css");

pub(crate) struct SessionContextState {
    pub(crate) generation: u64,
    pub(crate) branch_frozen: bool,
    pub(crate) pending_branch: Option<BranchKey>,
}

pub(crate) struct ReviewAppState {
    pub(super) session_token: String,
    pub(crate) git: Arc<dyn GitPort>,
    pub(crate) store: Arc<dyn ReviewStorePort>,
    pub(crate) worktree: WorktreeRoot,
    pub(crate) explicit_base: Option<String>,
    pub(crate) snapshots: RwLock<SnapshotCache>,
    pub(crate) record: RwLock<ReviewRecord>,
    pub(crate) context: RwLock<SessionContextState>,
    pub(crate) events_tx: broadcast::Sender<ReviewEvent>,
    pub(crate) shutdown_rx: tokio_watch::Receiver<bool>,
    pub(crate) record_lock: AsyncMutex<()>,
    client: Client,
    plantuml_server: String,
}

impl ReviewAppState {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        git: Arc<dyn GitPort>,
        store: Arc<dyn ReviewStorePort>,
        explicit_base: Option<String>,
        initial_snapshot: ReviewSnapshot,
        record: ReviewRecord,
        session_token: String,
        client: Client,
        plantuml_server: String,
        shutdown_rx: tokio_watch::Receiver<bool>,
    ) -> Self {
        let worktree = initial_snapshot.worktree.clone();
        let (events_tx, _) = broadcast::channel(BROADCAST_CAPACITY);
        Self {
            session_token,
            git,
            store,
            worktree,
            explicit_base,
            snapshots: RwLock::new(SnapshotCache::new(initial_snapshot)),
            record: RwLock::new(record),
            context: RwLock::new(SessionContextState {
                generation: 0,
                branch_frozen: false,
                pending_branch: None,
            }),
            events_tx,
            shutdown_rx,
            record_lock: AsyncMutex::new(()),
            client,
            plantuml_server: crate::plantuml::server_from_value(Some(&plantuml_server)),
        }
    }

    fn owned_shell_context(&self) -> OwnedShellContext {
        let (branch_frozen, pending_branch) = {
            let ctx = self
                .context
                .read()
                .expect("context state lock should not poison");
            (
                ctx.branch_frozen,
                ctx.pending_branch.as_ref().map(BranchKey::to_string),
            )
        };
        let cache = self
            .snapshots
            .read()
            .expect("snapshot cache lock should not poison");
        let head = cache.head();
        OwnedShellContext {
            base: head.base.clone(),
            branch: head.branch.to_string(),
            head_sha: head.head_sha.as_str().to_owned(),
            short_head: head.head_sha.short().to_owned(),
            snapshot_id: head.id.get(),
            branch_frozen,
            pending_branch,
        }
    }

    fn active_branch(&self) -> BranchKey {
        self.snapshots
            .read()
            .expect("snapshot cache lock should not poison")
            .head()
            .branch
            .clone()
    }

    fn diagram_for_branch(&self, id: SnapshotId, branch: &BranchKey, key: &str) -> Option<Diagram> {
        self.snapshots
            .read()
            .expect("snapshot cache lock should not poison")
            .get_for_branch(id, branch)?
            .diagrams
            .get(key)
            .cloned()
    }
}

struct OwnedShellContext {
    base: String,
    branch: String,
    head_sha: String,
    short_head: String,
    snapshot_id: u64,
    branch_frozen: bool,
    pending_branch: Option<String>,
}

impl OwnedShellContext {
    fn as_ref<'a>(&'a self, session_token: &'a str) -> ShellContext<'a> {
        ShellContext {
            session_token,
            base: &self.base,
            branch: &self.branch,
            head_sha: &self.head_sha,
            short_head: &self.short_head,
            snapshot_id: self.snapshot_id,
            branch_frozen: self.branch_frozen,
            pending_branch: self.pending_branch.as_deref(),
        }
    }
}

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

#[derive(Clone, Debug, Serialize)]
struct FileViewResponse {
    path: String,
    kind: &'static str,
    status: Option<&'static str>,
    old_path: Option<String>,
    snapshot_id: u64,
    line_count: Option<usize>,
    byte_size: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    sections: Option<Vec<EvaluatedSection>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    section_counts: Option<SectionCounts>,
    html: String,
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
        .route("/review/sections/reviewed", post(mark_reviewed))
        .route("/review/events", get(events_stream))
        .route("/review/context/reload", post(context_reload))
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

fn error_response(status: StatusCode, error: &'static str, message: String) -> Response {
    (status, Json(ErrorResponse { error, message })).into_response()
}

fn conflict_response(error: &'static str, message: String) -> Response {
    error_response(StatusCode::CONFLICT, error, message)
}

fn snapshot_conflict_response(
    state: &ReviewAppState,
    wants_json: bool,
    message: String,
) -> Response {
    if wants_json {
        conflict_response("snapshot_mismatch", message)
    } else {
        let shell = state.owned_shell_context();
        page::conflict_html(&shell.as_ref(&state.session_token), &message)
    }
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
    let (branch_frozen, pending_branch) = {
        let ctx = state
            .context
            .read()
            .expect("context state lock should not poison");
        (
            ctx.branch_frozen,
            ctx.pending_branch.as_ref().map(BranchKey::to_string),
        )
    };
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

    let mut docs_entries = Vec::new();
    let mut code_entries = Vec::new();
    for file in &head.changed_files {
        let (status, old_path) = status_fields(&file.status);
        let section_counts = match head.changed_contents.get(&file.path) {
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
    FilesResponse {
        base: head.base.clone(),
        branch: head.branch.to_string(),
        head_sha: head.head_sha.as_str().to_owned(),
        short_head: head.head_sha.short().to_owned(),
        snapshot_id: head.id.get(),
        branch_frozen,
        pending_branch,
        specs_and_docs: docs_entries.into_iter().map(|(_, entry)| entry).collect(),
        code_and_tests: code_entries,
    }
}

async fn list_files(State(state): State<Arc<ReviewAppState>>) -> impl IntoResponse {
    Json(build_files_response(&state))
}

async fn workbench_shell(State(state): State<Arc<ReviewAppState>>) -> Response {
    let shell = state.owned_shell_context();
    Html(page::render_workbench_shell(
        &shell.as_ref(&state.session_token),
        None,
    ))
    .into_response()
}

struct ViewSnapshotMeta {
    id: SnapshotId,
    is_head: bool,
    branch: BranchKey,
    worktree: WorktreeRoot,
    tracked_paths: std::collections::HashSet<String>,
    visible_untracked_paths: std::collections::HashSet<String>,
    deleted_paths: std::collections::HashSet<String>,
    deleted: bool,
    file_status: Option<FileStatus>,
    cached_entry: Option<CachedFileEntry>,
}

enum SnapshotLookup {
    Found(Box<ViewSnapshotMeta>),
    Missing(String),
}

fn lookup_snapshot_for_view(
    state: &ReviewAppState,
    raw_snapshot_id: Option<&str>,
    relative_path: &str,
) -> SnapshotLookup {
    let cache = state
        .snapshots
        .read()
        .expect("snapshot cache lock should not poison");
    let head = cache.head();
    let head_id = head.id;
    let active_branch = head.branch.clone();
    let requested_id = match raw_snapshot_id {
        Some(raw) => match raw.parse::<u64>() {
            Ok(value) => SnapshotId::new(value),
            Err(_) => {
                return SnapshotLookup::Missing(format!(
                    "Requested snapshot_id '{raw}' does not match active snapshot {}.",
                    head_id.get()
                ))
            }
        },
        None => head_id,
    };
    let Some(snapshot) = cache.get_for_branch(requested_id, &active_branch) else {
        return SnapshotLookup::Missing(format!(
            "Requested snapshot_id '{}' is unavailable for branch '{}'.",
            requested_id.get(),
            active_branch
        ));
    };
    let is_head = requested_id == head_id;
    let deleted = snapshot.deleted_paths.contains(relative_path);
    let file_status = snapshot.changed_lookup.get(relative_path).cloned();
    let cached_entry = snapshot.file_entry(relative_path).cloned();
    SnapshotLookup::Found(Box::new(ViewSnapshotMeta {
        id: requested_id,
        is_head,
        branch: active_branch,
        worktree: snapshot.worktree.clone(),
        tracked_paths: snapshot.tracked_paths.clone(),
        visible_untracked_paths: snapshot.visible_untracked_paths.clone(),
        deleted_paths: snapshot.deleted_paths.clone(),
        deleted,
        file_status,
        cached_entry,
    }))
}

async fn resolve_entry_for_view(
    state: &ReviewAppState,
    meta: &ViewSnapshotMeta,
    relative_path: &str,
) -> Result<CachedFileEntry, Response> {
    if let Some(entry) = &meta.cached_entry {
        return Ok(entry.clone());
    }
    if !containment::is_path_allowed(
        relative_path,
        &meta.tracked_paths,
        &meta.visible_untracked_paths,
    ) {
        return Err(StatusCode::NOT_FOUND.into_response());
    }
    if !meta.is_head {
        return Err(conflict_response(
            "snapshot_mismatch",
            format!(
                "Unchanged file '{relative_path}' is not cached in snapshot {}.",
                meta.id.get()
            ),
        ));
    }
    let worktree = meta.worktree.clone();
    let path_owned = relative_path.to_owned();
    let tracked = meta.tracked_paths.clone();
    let untracked = meta.visible_untracked_paths.clone();
    let loaded = tokio::task::spawn_blocking(move || {
        load_cached_file_entry(&worktree, &path_owned, &tracked, &untracked)
    })
    .await
    .ok()
    .flatten();
    let Some(entry) = loaded else {
        return Err(StatusCode::NOT_FOUND.into_response());
    };
    let mut cache = state
        .snapshots
        .write()
        .expect("snapshot cache lock should not poison");
    if cache.head_id() == meta.id && cache.head().branch == meta.branch {
        cache.cache_viewed_file_on_head(relative_path.to_owned(), entry.clone());
    }
    Ok(entry)
}

fn render_cached_entry(
    state: &ReviewAppState,
    meta: &ViewSnapshotMeta,
    relative_path: &str,
    entry: CachedFileEntry,
) -> (
    RenderedFileView,
    Option<Vec<EvaluatedSection>>,
    Option<SectionCounts>,
) {
    match entry {
        CachedFileEntry::Deleted => (page::deleted_notice_view(), None, None),
        CachedFileEntry::Oversized {
            byte_size,
            max_allowed,
            revision,
        } => (
            page::oversized_notice_view(byte_size, max_allowed, revision),
            None,
            None,
        ),
        CachedFileEntry::Binary { revision } => (page::binary_notice_view(revision), None, None),
        CachedFileEntry::Text {
            content,
            byte_size,
            revision,
            sections,
        } => {
            let (evaluated, section_counts) = match sections {
                Some(ref list) => {
                    let record = state.record.read().expect("record lock should not poison");
                    let evaluated =
                        evaluate_section_statuses(list, record.sections.get(relative_path));
                    let counts = compute_section_counts(&evaluated);
                    (Some(evaluated), Some(counts))
                }
                None => (None, None),
            };
            let (rendered, diagrams) = page::render_text_view(
                &state.session_token,
                meta.id.get(),
                relative_path,
                &content,
                byte_size,
                revision,
                evaluated.as_deref().unwrap_or(&[]),
                |candidate| {
                    containment::is_path_allowed(
                        candidate,
                        &meta.tracked_paths,
                        &meta.visible_untracked_paths,
                    ) || meta.deleted_paths.contains(candidate)
                },
            );
            if !diagrams.is_empty() {
                let mut cache = state
                    .snapshots
                    .write()
                    .expect("snapshot cache lock should not poison");
                for (key, diagram) in diagrams {
                    cache.store_diagram_for_branch(meta.id, &meta.branch, key, diagram);
                }
            }
            (rendered, evaluated, section_counts)
        }
    }
}

async fn file_view(
    State(state): State<Arc<ReviewAppState>>,
    OriginalUri(uri): OriginalUri,
) -> Response {
    let wants_json = query_param(&uri, "format") == Some("json");
    let raw_snapshot_id = query_param(&uri, "snapshot_id");
    let relative_path = normalize_view_path(&uri);

    let meta = match lookup_snapshot_for_view(
        &state,
        raw_snapshot_id,
        relative_path.as_deref().unwrap_or(""),
    ) {
        SnapshotLookup::Found(meta) => meta,
        SnapshotLookup::Missing(message) => {
            return snapshot_conflict_response(&state, wants_json, message);
        }
    };

    let Some(relative_path) = relative_path else {
        return view_not_found(&state, wants_json);
    };

    let (rendered, sections, section_counts) = if meta.deleted {
        (page::deleted_notice_view(), None, None)
    } else {
        let entry = match resolve_entry_for_view(&state, &meta, &relative_path).await {
            Ok(entry) => entry,
            Err(err_res) if err_res.status() == StatusCode::NOT_FOUND => {
                return view_not_found(&state, wants_json);
            }
            Err(err_res) => {
                let message = format!(
                    "Unchanged file '{relative_path}' is not cached in snapshot {}.",
                    meta.id.get()
                );
                let _ = err_res;
                return snapshot_conflict_response(&state, wants_json, message);
            }
        };
        render_cached_entry(&state, &meta, &relative_path, entry)
    };

    let (status, old_path) = meta
        .file_status
        .as_ref()
        .map(status_fields)
        .map(|(s, o)| (Some(s), o))
        .unwrap_or((None, None));

    if wants_json {
        return Json(FileViewResponse {
            path: relative_path,
            kind: rendered.kind,
            status,
            old_path,
            snapshot_id: meta.id.get(),
            line_count: rendered.line_count,
            byte_size: rendered.byte_size,
            sections,
            section_counts,
            html: rendered.html,
        })
        .into_response();
    }

    let shell = state.owned_shell_context();
    let payload = PreloadedView {
        path: &relative_path,
        status,
        old_path: old_path.as_deref(),
        rendered: &rendered,
    };
    Html(page::render_workbench_shell(
        &shell.as_ref(&state.session_token),
        Some(payload),
    ))
    .into_response()
}

fn view_not_found(state: &ReviewAppState, wants_json: bool) -> Response {
    if wants_json {
        return error_response(
            StatusCode::NOT_FOUND,
            "not_found",
            "Requested file is not available in this review session.".to_owned(),
        );
    }
    let shell = state.owned_shell_context();
    page::not_found_html(&shell.as_ref(&state.session_token))
}

async fn not_found_response(State(state): State<Arc<ReviewAppState>>) -> Response {
    let shell = state.owned_shell_context();
    page::not_found_html(&shell.as_ref(&state.session_token))
}

async fn diagram(
    State(state): State<Arc<ReviewAppState>>,
    AxumPath((snapshot_id, key)): AxumPath<(String, String)>,
) -> Response {
    let Ok(parsed_id) = snapshot_id.parse::<u64>() else {
        return conflict_response(
            "snapshot_mismatch",
            format!("Requested snapshot_id '{snapshot_id}' is invalid."),
        );
    };
    let snap_id = SnapshotId::new(parsed_id);
    let active_branch = state.active_branch();
    let exists = state
        .snapshots
        .read()
        .expect("snapshot cache lock should not poison")
        .get_for_branch(snap_id, &active_branch)
        .is_some();
    if !exists {
        return conflict_response(
            "snapshot_mismatch",
            format!("Requested snapshot_id '{snapshot_id}' is unavailable for branch '{active_branch}'."),
        );
    }
    let Some(diagram) = state.diagram_for_branch(snap_id, &active_branch, &key) else {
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

async fn mark_reviewed(
    State(state): State<Arc<ReviewAppState>>,
    Json(payload): Json<MarkReviewedRequest>,
) -> Response {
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
            Err(response) => return response,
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
    let mut new_record = match state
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
    let new_snapshot = match tokio::task::spawn_blocking(move || {
        super::snapshot::build_review_snapshot(new_id, worktree_snapshot)
    })
    .await
    {
        Ok(snapshot) => snapshot,
        Err(err) => {
            return error_response(
                StatusCode::INTERNAL_SERVER_ERROR,
                "snapshot_error",
                err.to_string(),
            );
        }
    };
    let mut candidate_record = new_record.clone();
    if sync_section_orders(&mut candidate_record, &new_snapshot)
        && state
            .store
            .save(&state.worktree, &candidate_record)
            .await
            .is_ok()
    {
        new_record = candidate_record;
    }
    state
        .snapshots
        .write()
        .expect("snapshot cache lock should not poison")
        .clear_and_reset(new_snapshot);
    *state.record.write().expect("record lock should not poison") = new_record;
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
    Json(build_files_response(&state)).into_response()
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
    use tokio::sync::watch as tokio_watch;
    use tower::ServiceExt;

    use super::{router, ReviewAppState};
    use crate::{
        review::{
            containment::MAX_REVIEW_FILE_BYTES,
            git::GitError,
            page::diagram_key,
            snapshot::build_review_snapshot,
            store::StoreError,
            types::{
                BranchKey, ChangedFile, CommitSha, FileStatus, ReviewRecord, SnapshotId,
                WorktreeRoot,
            },
            watch::{run_watcher, ReviewEvent},
            GitPort, ReviewStorePort, WatchConfig, WorktreeSnapshot,
        },
        viewer::{content_security_policy, renderer_client},
    };

    const TEST_TOKEN: &str = "deadbeef01234567deadbeef01234567";

    struct FakeGit {
        state: Mutex<Result<WorktreeSnapshot, String>>,
        current_branch: Mutex<BranchKey>,
    }

    impl FakeGit {
        fn new(snapshot: WorktreeSnapshot) -> Self {
            let branch = snapshot.branch.clone();
            Self {
                state: Mutex::new(Ok(snapshot)),
                current_branch: Mutex::new(branch),
            }
        }

        fn set_snapshot(&self, snapshot: WorktreeSnapshot) {
            *self.current_branch.lock().unwrap() = snapshot.branch.clone();
            *self.state.lock().unwrap() = Ok(snapshot);
        }

        fn set_branch_only(&self, branch: BranchKey) {
            *self.current_branch.lock().unwrap() = branch;
        }

        fn set_inspect_error(&self, message: &str) {
            *self.state.lock().unwrap() = Err(message.to_owned());
        }
    }

    impl GitPort for FakeGit {
        fn inspect_worktree<'a>(
            &'a self,
            _invocation_directory: &'a Path,
            _target: Option<&'a Path>,
            _explicit_base: Option<&'a str>,
        ) -> Pin<Box<dyn Future<Output = Result<WorktreeSnapshot, GitError>> + Send + 'a>> {
            let result = self.state.lock().unwrap().clone();
            Box::pin(async move { result.map_err(GitError::UnresolvableBase) })
        }

        fn current_branch<'a>(
            &'a self,
            _worktree: &'a Path,
        ) -> Pin<Box<dyn Future<Output = Result<BranchKey, GitError>> + Send + 'a>> {
            let branch = self.current_branch.lock().unwrap().clone();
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
        Arc<FakeGit>,
        Arc<MemoryStore>,
        tokio_watch::Sender<bool>,
    ) {
        let git = Arc::new(FakeGit::new(snapshot.clone()));
        let store = Arc::new(MemoryStore::new());
        let record = ReviewRecord::new(&snapshot.worktree, snapshot.branch.clone());
        let initial = build_review_snapshot(SnapshotId::new(1), snapshot);
        let (shutdown_tx, shutdown_rx) = tokio_watch::channel(false);
        let state = Arc::new(ReviewAppState::new(
            git.clone(),
            store.clone(),
            None,
            initial,
            record,
            TEST_TOKEN.to_owned(),
            renderer_client().unwrap(),
            plantuml_server,
            shutdown_rx,
        ));
        (state, git, store, shutdown_tx)
    }

    fn build_router(snapshot: WorktreeSnapshot, plantuml_server: String) -> Router {
        let (state, _, _, _tx) = build_state(snapshot, plantuml_server);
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
        let (state, _, store, _tx) = build_state(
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
        ] {
            let res = app
                .clone()
                .oneshot(authed_post("/review/sections/reviewed", invalid_payload))
                .await
                .unwrap();
            assert_eq!(res.status(), StatusCode::BAD_REQUEST);
        }

        let traversal = app
            .clone()
            .oneshot(authed_post(
                "/review/sections/reviewed",
                serde_json::json!({ "path": "../x.md", "scope": { "kind": "file" }, "snapshot_id": 1 }),
            ))
            .await
            .unwrap();
        assert_eq!(traversal.status(), StatusCode::NOT_FOUND);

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
        let (state, _, _, _tx) = build_state(snap1_ws.clone(), "http://127.0.0.1:1".to_owned());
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
    async fn watcher_coalescing_five_rapid_saves_then_emits_single_worktree_updated_event() {
        let f = Fixture::new("watcher-coalesce");
        f.write("docs/spec.md", b"# One\nSave 0\n# Two\nStatic\n");
        let ws = f.snapshot(
            vec!["docs/spec.md"],
            vec![],
            vec![ChangedFile {
                path: "docs/spec.md".to_owned(),
                status: FileStatus::Modified,
            }],
            "origin/main",
            "refs/heads/main",
        );
        let (state, _, _, shutdown_tx) = build_state(ws, "http://127.0.0.1:1".to_owned());
        let mut rx = state.events_tx.subscribe();
        let watcher = tokio::spawn(run_watcher(
            state.clone(),
            WatchConfig {
                poll_interval: Duration::from_millis(25),
                coalesce_window: Duration::from_millis(140),
                max_coalesce_delay: Duration::from_millis(500),
            },
            shutdown_tx.subscribe(),
        ));

        for save in 1..=5 {
            f.write(
                "docs/spec.md",
                format!("# One\nSave {save} {}\n# Two\nStatic\n", "x".repeat(save)).as_bytes(),
            );
            tokio::time::sleep(Duration::from_millis(15)).await;
        }

        let event = tokio::time::timeout(Duration::from_secs(2), rx.recv())
            .await
            .expect("coalesced event should arrive")
            .expect("broadcast channel should stay open");
        assert!(matches!(
            event,
            ReviewEvent::WorktreeUpdated {
                snapshot_id: 2,
                changed_file_count: 1,
                updated_section_count: 1,
                head_changed: false,
                ..
            }
        ));
        assert!(
            tokio::time::timeout(Duration::from_millis(220), rx.recv())
                .await
                .is_err(),
            "burst should produce only one coalesced event"
        );
        shutdown_tx.send_replace(true);
        let _ = watcher.await;
    }

    #[tokio::test]
    async fn branch_switch_then_freezes_and_context_reload_preserves_state_on_base_incompatible() {
        let f = Fixture::new("branch-switch");
        f.write("docs/a.md", b"# Alpha\nBody\n");
        f.write("docs/b.md", b"# Beta\nBody\n");
        let feat_a = f.snapshot(
            vec!["docs/a.md"],
            vec![],
            vec![ChangedFile {
                path: "docs/a.md".to_owned(),
                status: FileStatus::Modified,
            }],
            "origin/main",
            "refs/heads/feat-a",
        );
        let (state, git, _, shutdown_tx) = build_state(feat_a, "http://127.0.0.1:1".to_owned());
        let app = router(state.clone());
        let mut rx = state.events_tx.subscribe();
        let watcher = tokio::spawn(run_watcher(
            state.clone(),
            WatchConfig {
                poll_interval: Duration::from_millis(20),
                coalesce_window: Duration::from_millis(40),
                max_coalesce_delay: Duration::from_millis(100),
            },
            shutdown_tx.subscribe(),
        ));

        git.set_branch_only(BranchKey::named("refs/heads/feat-b").unwrap());
        let event = tokio::time::timeout(Duration::from_secs(2), rx.recv())
            .await
            .expect("branch_changed event should arrive")
            .expect("channel should stay open");
        assert_eq!(
            event,
            ReviewEvent::BranchChanged {
                old_branch: "refs/heads/feat-a".to_owned(),
                new_branch: "refs/heads/feat-b".to_owned(),
            }
        );

        let files_frozen = app
            .clone()
            .oneshot(authed_get("/review/files"))
            .await
            .unwrap();
        let files_frozen_json: serde_json::Value =
            serde_json::from_str(&body_string(files_frozen).await).unwrap();
        assert_eq!(files_frozen_json["branch_frozen"], true);
        assert_eq!(files_frozen_json["pending_branch"], "refs/heads/feat-b");

        git.set_inspect_error("Base 'origin/main' shares no common ancestor with HEAD");
        let incompatible = app
            .clone()
            .oneshot(authed_post("/review/context/reload", serde_json::json!({})))
            .await
            .unwrap();
        assert_eq!(incompatible.status(), StatusCode::CONFLICT);
        let incomp_json: serde_json::Value =
            serde_json::from_str(&body_string(incompatible).await).unwrap();
        assert_eq!(incomp_json["error"], "base_incompatible");
        assert_eq!(
            state.snapshots.read().unwrap().head().branch.as_str(),
            "refs/heads/feat-a"
        );
        assert!(state.context.read().unwrap().branch_frozen);

        git.set_snapshot(f.snapshot(
            vec!["docs/b.md"],
            vec![],
            vec![ChangedFile {
                path: "docs/b.md".to_owned(),
                status: FileStatus::Added,
            }],
            "origin/main",
            "refs/heads/feat-b",
        ));
        let reloaded = app
            .oneshot(authed_post("/review/context/reload", serde_json::json!({})))
            .await
            .unwrap();
        assert_eq!(reloaded.status(), StatusCode::OK);
        let reloaded_json: serde_json::Value =
            serde_json::from_str(&body_string(reloaded).await).unwrap();
        assert_eq!(reloaded_json["branch"], "refs/heads/feat-b");
        assert_eq!(reloaded_json["branch_frozen"], false);
        assert!(reloaded_json.get("pending_branch").is_none());
        assert_eq!(reloaded_json["snapshot_id"], 2);
        assert_eq!(reloaded_json["specs_and_docs"][0]["path"], "docs/b.md");

        shutdown_tx.send_replace(true);
        let _ = watcher.await;
    }
}
