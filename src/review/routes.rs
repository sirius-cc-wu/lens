use std::{collections::HashMap, convert::Infallible, path::Path, sync::Arc, time::Duration};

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
    comments, containment,
    export::{build_export_payload, render_export, ReviewExportFormat},
    page,
    sections::{
        compute_section_counts, evaluate_section_statuses, EvaluatedSection, MarkdownSection,
        SectionCounts,
    },
    snapshot::CachedFileEntry,
    state::{resync_sse_event, RecordUpdateError, ReloadContextError, ReviewAppState},
    types::SectionKey,
    views::{
        conflict_response, diagram, error_response, file_view, parse_snapshot_id_param,
        query_param, resolve_entry_for_view, resolve_view_snapshot, status_fields,
        ResolveEntryError,
    },
};
use crate::{
    target::{document_kind, DocumentKind},
    viewer::{
        content_security_policy, document_content_stylesheet, embedded_asset, katex_script,
        katex_stylesheet, mermaid_script, viewer_media_script,
    },
};

const TOKEN_HEADER: &str = "x-lens-token";
const SSE_KEEPALIVE_INTERVAL: Duration = Duration::from_secs(15);
const REVIEW_SCRIPT: &str = include_str!("../viewer/assets/review.js");
const REVIEW_DIFF_SCRIPT: &str = include_str!("../viewer/assets/review-diff.js");
const REVIEW_LIGHTBOX_SCRIPT: &str = include_str!("../viewer/assets/review-lightbox.js");
const REVIEW_UI_SCRIPT: &str = include_str!("../viewer/assets/review-ui.js");
const REVIEW_PRESERVATION_SCRIPT: &str = include_str!("../viewer/assets/review-preservation.js");
const REVIEW_SSE_SCRIPT: &str = include_str!("../viewer/assets/review-sse.js");
const REVIEW_EXPORT_MODAL_SCRIPT: &str = include_str!("../viewer/assets/review-export-modal.js");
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

fn default_reviewed() -> bool {
    true
}

#[derive(Debug, Deserialize)]
struct MarkReviewedRequest {
    path: String,
    scope: MarkReviewedScope,
    snapshot_id: u64,
    #[serde(default = "default_reviewed")]
    reviewed: bool,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum MarkReviewedScope {
    Section {
        #[serde(flatten)]
        key: SectionKey,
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
        .route(
            "/review/comments/:id/resolve",
            post(comments::resolve_comment),
        )
        .route("/review/export", get(export_handler))
        .route("/review/events", get(events_stream))
        .route("/review/context/reload", post(context_reload))
        .route("/review-ui.js", get(review_ui_script))
        .route("/review-diff.js", get(review_diff_script))
        .route("/review-lightbox.js", get(review_lightbox_script))
        .route("/review.js", get(review_script))
        .route("/review-preservation.js", get(review_preservation_script))
        .route("/review-sse.js", get(review_sse_script))
        .route("/review-export-modal.js", get(review_export_modal_script))
        .route("/review-comments.js", get(review_comments_script))
        .route("/review.css", get(review_stylesheet))
        .route("/viewer-media.js", get(viewer_media_script_route))
        .route(
            "/document-content.css",
            get(document_content_stylesheet_route),
        )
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
    let record = state.record_snapshot();
    let mut orphaned_counts = HashMap::<String, usize>::new();
    for comment in &record.comments {
        if comment.orphaned && !comment.is_resolved() {
            *orphaned_counts
                .entry(comment.anchor.path().to_owned())
                .or_insert(0) += 1;
        }
    }
    let requested_id = parse_snapshot_id_param(state, raw_snapshot_id)?;
    let (snapshot, _) = state
        .resolve_snapshot(requested_id)
        .map_err(|mismatch| mismatch.message)?;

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
                    evaluate_section_statuses(sections, record.sections.get(&file.path));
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

async fn export_handler(
    State(state): State<Arc<ReviewAppState>>,
    OriginalUri(uri): OriginalUri,
) -> Response {
    let format = match query_param(&uri, "format") {
        None | Some("markdown") => ReviewExportFormat::Markdown,
        Some("json") => ReviewExportFormat::Json,
        Some(other) => {
            return error_response(
                StatusCode::BAD_REQUEST,
                "invalid_format",
                format!("Unsupported export format '{other}'; expected 'json' or 'markdown'."),
            );
        }
    };
    let include_resolved = match query_param(&uri, "include_resolved") {
        None | Some("false") => false,
        Some("true") => true,
        Some(other) => {
            return error_response(
                StatusCode::BAD_REQUEST,
                "invalid_include_resolved",
                format!("Invalid include_resolved value '{other}'; expected 'true' or 'false'."),
            );
        }
    };
    let record = state.record_snapshot();
    let section_orders = state.live_section_orders(&record);
    let payload = build_export_payload(&record, &section_orders, &HashMap::new(), include_resolved);
    let content_type = match format {
        ReviewExportFormat::Json => "application/json",
        ReviewExportFormat::Markdown => "text/markdown; charset=utf-8",
    };
    match render_export(&payload, format) {
        Ok(body) => (
            [(header::CONTENT_TYPE, HeaderValue::from_static(content_type))],
            body,
        )
            .into_response(),
        Err(err) => error_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            "export_error",
            err.to_string(),
        ),
    }
}

enum ReviewedMutation {
    Mark(Vec<(String, String)>),
    Unmark(Option<Vec<String>>),
}

fn branch_changed_conflict() -> Response {
    conflict_response(
        "branch_changed",
        "Branch changed; reload review context before marking sections reviewed.".to_owned(),
    )
}

enum ResolveMarkdownError {
    NotFound,
    SnapshotMismatch(String),
    InvalidScope(&'static str),
    UnknownSection,
}

impl ResolveMarkdownError {
    fn into_response(self) -> Response {
        match self {
            Self::NotFound => error_response(
                StatusCode::NOT_FOUND,
                "not_found",
                "Requested file is not available in this review session.".to_owned(),
            ),
            Self::SnapshotMismatch(message) => conflict_response("snapshot_mismatch", message),
            Self::InvalidScope(message) => {
                error_response(StatusCode::BAD_REQUEST, "invalid_scope", message.to_owned())
            }
            Self::UnknownSection => error_response(
                StatusCode::BAD_REQUEST,
                "unknown_section",
                "Requested section key does not exist in this snapshot.".to_owned(),
            ),
        }
    }
}

async fn resolve_markdown_sections(
    state: &ReviewAppState,
    path: &str,
    snapshot_id: u64,
) -> Result<(Vec<MarkdownSection>, bool), ResolveMarkdownError> {
    if containment::validate_relative_path(path).is_none() {
        return Err(ResolveMarkdownError::NotFound);
    }
    let resolved = resolve_view_snapshot(
        state,
        Some(super::types::SnapshotId::new(snapshot_id)),
        path,
    )
    .map_err(ResolveMarkdownError::SnapshotMismatch)?;
    let entry = if resolved.deleted {
        CachedFileEntry::Deleted
    } else {
        resolve_entry_for_view(state, &resolved, path)
            .await
            .map_err(|err| match err {
                ResolveEntryError::NotFound => ResolveMarkdownError::NotFound,
                ResolveEntryError::SnapshotMismatch(message) => {
                    ResolveMarkdownError::SnapshotMismatch(message)
                }
            })?
    };
    if !matches!(document_kind(Path::new(path)), Some(DocumentKind::Markdown)) {
        return Err(ResolveMarkdownError::InvalidScope(
            "Only Markdown text files support reviewed sections.",
        ));
    }
    let CachedFileEntry::Text {
        sections: Some(sections),
        ..
    } = entry
    else {
        return Err(ResolveMarkdownError::InvalidScope(
            "Deleted, oversized, or binary files cannot be marked reviewed.",
        ));
    };
    Ok((sections, resolved.is_head))
}

fn build_reviewed_mutation(
    scope: MarkReviewedScope,
    reviewed: bool,
    sections: &[MarkdownSection],
) -> Result<ReviewedMutation, ResolveMarkdownError> {
    match scope {
        MarkReviewedScope::File if reviewed => Ok(ReviewedMutation::Mark(
            sections
                .iter()
                .map(|sec| (sec.key_id.clone(), sec.hash.clone()))
                .collect(),
        )),
        MarkReviewedScope::File => Ok(ReviewedMutation::Unmark(None)),
        MarkReviewedScope::Section { key } => {
            let section = sections
                .iter()
                .find(|s| s.key == key)
                .ok_or(ResolveMarkdownError::UnknownSection)?;
            if reviewed {
                Ok(ReviewedMutation::Mark(vec![(
                    section.key_id.clone(),
                    section.hash.clone(),
                )]))
            } else {
                Ok(ReviewedMutation::Unmark(Some(vec![section.key_id.clone()])))
            }
        }
    }
}

async fn mark_reviewed(
    State(state): State<Arc<ReviewAppState>>,
    payload: Result<Json<MarkReviewedRequest>, JsonRejection>,
) -> Response {
    let Ok(Json(payload)) = payload else {
        let message = payload.unwrap_err().body_text();
        return error_response(StatusCode::BAD_REQUEST, "invalid_scope", message);
    };
    let guard = state.lock_record().await;
    if state.is_branch_frozen() {
        return branch_changed_conflict();
    }
    let (sections, is_head) =
        match resolve_markdown_sections(&state, &payload.path, payload.snapshot_id).await {
            Ok(resolved) => resolved,
            Err(err) => return err.into_response(),
        };
    let mutation = match build_reviewed_mutation(payload.scope, payload.reviewed, &sections) {
        Ok(mutation) => mutation,
        Err(err) => return err.into_response(),
    };
    let head_order = is_head.then(|| sections.iter().map(|s| s.key.clone()).collect());
    let path_for_update = payload.path.clone();
    let result = guard
        .update_record_locked(move |record| {
            let changed = match mutation {
                ReviewedMutation::Mark(u) => {
                    record.mark_sections_reviewed(&path_for_update, u, head_order)
                }
                ReviewedMutation::Unmark(k) => {
                    record.unmark_sections_reviewed(&path_for_update, k.as_deref(), head_order)
                }
            };
            let eval = evaluate_section_statuses(&sections, record.sections.get(&path_for_update));
            let counts = compute_section_counts(&eval);
            Ok::<_, Infallible>(((eval, counts), changed))
        })
        .await;
    match result {
        Ok((sections, section_counts)) => Json(MarkReviewedResponse {
            path: payload.path,
            snapshot_id: payload.snapshot_id,
            sections,
            section_counts,
        })
        .into_response(),
        Err(RecordUpdateError::BranchFrozen) => branch_changed_conflict(),
        Err(RecordUpdateError::Store(msg)) => {
            error_response(StatusCode::INTERNAL_SERVER_ERROR, "store_error", msg)
        }
        Err(RecordUpdateError::Mutation(never)) => match never {},
    }
}

async fn events_stream(
    State(state): State<Arc<ReviewAppState>>,
) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    let rx = state.subscribe_events();
    let shutdown_rx = state.shutdown_receiver();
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
    match state.reload_context().await {
        Ok(()) => match build_files_response(&state, None) {
            Ok(response) => Json(response).into_response(),
            Err(message) => {
                error_response(StatusCode::INTERNAL_SERVER_ERROR, "snapshot_error", message)
            }
        },
        Err(ReloadContextError::BaseIncompatible(message)) => {
            conflict_response("base_incompatible", message)
        }
        Err(ReloadContextError::Store(message)) => {
            error_response(StatusCode::INTERNAL_SERVER_ERROR, "store_error", message)
        }
        Err(ReloadContextError::Snapshot(message)) => {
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

async fn review_ui_script() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "text/javascript; charset=utf-8")],
        embedded_asset(REVIEW_UI_SCRIPT),
    )
}

async fn review_diff_script() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "text/javascript; charset=utf-8")],
        embedded_asset(REVIEW_DIFF_SCRIPT),
    )
}

async fn review_lightbox_script() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "text/javascript; charset=utf-8")],
        embedded_asset(REVIEW_LIGHTBOX_SCRIPT),
    )
}

async fn review_preservation_script() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "text/javascript; charset=utf-8")],
        embedded_asset(REVIEW_PRESERVATION_SCRIPT),
    )
}

async fn review_sse_script() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "text/javascript; charset=utf-8")],
        embedded_asset(REVIEW_SSE_SCRIPT),
    )
}

async fn review_export_modal_script() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "text/javascript; charset=utf-8")],
        embedded_asset(REVIEW_EXPORT_MODAL_SCRIPT),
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

async fn viewer_media_script_route() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "text/javascript; charset=utf-8")],
        viewer_media_script(),
    )
}

async fn document_content_stylesheet_route() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "text/css; charset=utf-8")],
        document_content_stylesheet(),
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
#[path = "routes_tests/mod.rs"]
mod tests;
