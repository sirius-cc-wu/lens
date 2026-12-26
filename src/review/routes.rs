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
#[path = "routes_tests/mod.rs"]
mod tests;
