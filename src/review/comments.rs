use std::{convert::Infallible, sync::Arc};

use axum::{
    extract::{rejection::JsonRejection, Path as AxumPath, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use serde::{de::DeserializeOwned, Deserialize, Serialize};

use super::{
    anchors::{
        cached_entry_anchor_state, compute_anchor_metadata, evaluate_comment_orphaned,
        AnchorMetadataError,
    },
    containment,
    snapshot::{load_cached_file_entry, CachedFileEntry},
    state::{RecordUpdateError, ReviewAppState},
    types::{
        Anchor, CommentBody, CommentId, CommentState, RecordMutationError, ReviewComment,
        SectionKey, Severity, SnapshotId,
    },
    views::{
        conflict_response, error_response, resolve_entry_for_view, resolve_view_snapshot,
        ResolveEntryError,
    },
};

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct CreateCommentRequest {
    anchor: Anchor,
    severity: Severity,
    body: String,
    snapshot_id: u64,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct UpdateCommentRequest {
    body: Option<String>,
    severity: Option<Severity>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ResolveCommentRequest {
    resolved: bool,
}

#[derive(Debug, Deserialize)]
pub(super) struct PublishCommentRequest {
    snapshot_id: u64,
}

#[derive(Debug, Serialize)]
struct DeleteCommentResponse {
    deleted: String,
}

#[derive(Debug, Serialize)]
struct PublishAllResponse {
    published: Vec<ReviewComment>,
}

enum PublishCommentError {
    SnapshotMismatch(String),
    Record(RecordMutationError),
}

fn decode_comment_json<T: DeserializeOwned>(
    payload: Result<Json<T>, JsonRejection>,
) -> Result<T, Box<Response>> {
    payload.map(|Json(value)| value).map_err(|rejection| {
        Box::new(error_response(
            StatusCode::BAD_REQUEST,
            "invalid_comment",
            rejection.body_text(),
        ))
    })
}

fn parse_comment_id(raw: String) -> Result<CommentId, Box<Response>> {
    CommentId::new(raw).map_err(|_| {
        Box::new(error_response(
            StatusCode::NOT_FOUND,
            "not_found",
            "Comment not found.".to_owned(),
        ))
    })
}

fn branch_frozen_response() -> Response {
    conflict_response(
        "branch_changed",
        "Branch changed; reload review context before modifying comments.".to_owned(),
    )
}

fn record_mutation_response(err: RecordMutationError, published_message: &str) -> Response {
    match err {
        RecordMutationError::NotFound => error_response(
            StatusCode::NOT_FOUND,
            "not_found",
            "Comment not found.".to_owned(),
        ),
        RecordMutationError::AlreadyPublished => {
            conflict_response("comment_published", published_message.to_owned())
        }
        RecordMutationError::NotPublished => {
            conflict_response("comment_not_published", err.to_string())
        }
        RecordMutationError::EmptyUpdate => {
            error_response(StatusCode::BAD_REQUEST, "empty_update", err.to_string())
        }
        RecordMutationError::InvalidBody(message) => {
            error_response(StatusCode::BAD_REQUEST, "invalid_body", message)
        }
    }
}

fn anchor_metadata_response(err: AnchorMetadataError) -> Response {
    match err {
        AnchorMetadataError::UnknownSection => error_response(
            StatusCode::BAD_REQUEST,
            "unknown_section",
            "Requested section key does not exist in this snapshot.".to_owned(),
        ),
        AnchorMetadataError::InvalidAnchor(message) => error_response(
            StatusCode::BAD_REQUEST,
            "invalid_anchor",
            message.to_owned(),
        ),
        AnchorMetadataError::InvalidLineRange(message) => {
            error_response(StatusCode::BAD_REQUEST, "invalid_line_range", message)
        }
    }
}

fn section_order_from_entry(entry: Option<&CachedFileEntry>) -> Option<Vec<SectionKey>> {
    match entry {
        Some(CachedFileEntry::Text {
            sections: Some(sections),
            ..
        }) => Some(sections.iter().map(|section| section.key.clone()).collect()),
        _ => None,
    }
}

async fn resolve_head_orphan_and_order(
    state: &ReviewAppState,
    is_head: bool,
    source_entry: &CachedFileEntry,
    path: &str,
    comment: &ReviewComment,
) -> (bool, Option<Vec<SectionKey>>) {
    if is_head {
        return (false, section_order_from_entry(Some(source_entry)));
    }
    let head = state.head_snapshot();
    let head_entry = if head.deleted_paths.contains(path) {
        None
    } else if let Some(cached) = state.cached_file_entry(head.id, path) {
        Some(cached)
    } else {
        let path_owned = path.to_owned();
        let head_for_load = head.clone();
        tokio::task::spawn_blocking(move || {
            load_cached_file_entry(head_for_load.contained_scope(), &path_owned)
        })
        .await
        .ok()
        .flatten()
    };
    let orphaned =
        evaluate_comment_orphaned(comment, &cached_entry_anchor_state(head_entry.as_ref()));
    (orphaned, section_order_from_entry(head_entry.as_ref()))
}

pub(super) async fn list_comments(State(state): State<Arc<ReviewAppState>>) -> Response {
    Json(state.record_snapshot().comments).into_response()
}

pub(super) async fn create_comment(
    State(state): State<Arc<ReviewAppState>>,
    payload: Result<Json<CreateCommentRequest>, JsonRejection>,
) -> Response {
    let payload = match decode_comment_json(payload) {
        Ok(value) => value,
        Err(response) => return *response,
    };
    let guard = state.lock_record().await;
    if state.is_branch_frozen() {
        return branch_frozen_response();
    }
    let body = match CommentBody::new(&payload.body) {
        Ok(body) => body,
        Err(err) => {
            return error_response(StatusCode::BAD_REQUEST, "invalid_body", err.to_string());
        }
    };
    let path = payload.anchor.path().to_owned();
    if containment::validate_relative_path(&path).is_none() {
        return error_response(
            StatusCode::NOT_FOUND,
            "not_found",
            "Requested file is not available in this review session.".to_owned(),
        );
    }
    let requested = Some(SnapshotId::new(payload.snapshot_id));
    let resolved = match resolve_view_snapshot(&state, requested, &path) {
        Ok(resolved) => resolved,
        Err(message) => return conflict_response("snapshot_mismatch", message),
    };
    let entry = if resolved.deleted {
        CachedFileEntry::Deleted
    } else {
        match resolve_entry_for_view(&state, &resolved, &path).await {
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
    let (anchor_hash, snippet) = match compute_anchor_metadata(&path, &payload.anchor, &entry) {
        Ok(pair) => pair,
        Err(err) => return anchor_metadata_response(err),
    };
    let id = match CommentId::generate() {
        Ok(id) => id,
        Err(err) => {
            return error_response(
                StatusCode::INTERNAL_SERVER_ERROR,
                "id_generation_error",
                err.to_string(),
            );
        }
    };
    let mut comment = ReviewComment {
        id,
        created_at: state.clock.now_rfc3339(),
        severity: payload.severity,
        state: CommentState::Draft,
        body,
        anchor: payload.anchor,
        anchor_hash,
        snippet,
        orphaned: false,
    };
    let (orphaned, head_section_order) =
        resolve_head_orphan_and_order(&state, resolved.is_head, &entry, &path, &comment).await;
    comment.orphaned = orphaned;
    let saved_comment = comment.clone();
    match guard
        .update_record_locked(move |record| {
            record.add_draft(saved_comment);
            if let Some(order) = head_section_order {
                record.section_orders.insert(path, order);
            }
            Ok::<_, Infallible>(((), true))
        })
        .await
    {
        Ok(()) => (StatusCode::CREATED, Json(comment)).into_response(),
        Err(RecordUpdateError::BranchFrozen) => branch_frozen_response(),
        Err(RecordUpdateError::Store(message)) => {
            error_response(StatusCode::INTERNAL_SERVER_ERROR, "store_error", message)
        }
        Err(RecordUpdateError::Mutation(never)) => match never {},
    }
}

pub(super) async fn update_comment(
    State(state): State<Arc<ReviewAppState>>,
    AxumPath(id): AxumPath<String>,
    payload: Result<Json<UpdateCommentRequest>, JsonRejection>,
) -> Response {
    let payload = match decode_comment_json(payload) {
        Ok(value) => value,
        Err(response) => return *response,
    };
    let comment_id = match parse_comment_id(id) {
        Ok(id) => id,
        Err(response) => return *response,
    };
    let result = state
        .update_record_if_unfrozen(move |record| {
            let updated =
                record.edit_draft(&comment_id, payload.body.as_deref(), payload.severity)?;
            Ok((updated, true))
        })
        .await;
    match result {
        Ok(updated) => Json(updated).into_response(),
        Err(RecordUpdateError::BranchFrozen) => branch_frozen_response(),
        Err(RecordUpdateError::Store(message)) => {
            error_response(StatusCode::INTERNAL_SERVER_ERROR, "store_error", message)
        }
        Err(RecordUpdateError::Mutation(err)) => {
            record_mutation_response(err, "Published comments cannot be edited.")
        }
    }
}

pub(super) async fn delete_comment(
    State(state): State<Arc<ReviewAppState>>,
    AxumPath(id): AxumPath<String>,
) -> Response {
    let comment_id = match parse_comment_id(id) {
        Ok(id) => id,
        Err(response) => return *response,
    };
    let deleted_id = comment_id.as_str().to_owned();
    let result = state
        .update_record_if_unfrozen(move |record| {
            record.delete_draft(&comment_id)?;
            Ok(((), true))
        })
        .await;
    match result {
        Ok(()) => Json(DeleteCommentResponse {
            deleted: deleted_id,
        })
        .into_response(),
        Err(RecordUpdateError::BranchFrozen) => branch_frozen_response(),
        Err(RecordUpdateError::Store(message)) => {
            error_response(StatusCode::INTERNAL_SERVER_ERROR, "store_error", message)
        }
        Err(RecordUpdateError::Mutation(err)) => {
            record_mutation_response(err, "Published comments cannot be deleted.")
        }
    }
}

pub(super) async fn publish_comment(
    State(state): State<Arc<ReviewAppState>>,
    AxumPath(id): AxumPath<String>,
    payload: Result<Json<PublishCommentRequest>, JsonRejection>,
) -> Response {
    let payload = match decode_comment_json(payload) {
        Ok(value) => value,
        Err(response) => return *response,
    };
    let comment_id = match parse_comment_id(id) {
        Ok(id) => id,
        Err(response) => return *response,
    };
    let state_for_resolve = state.clone();
    let requested_snapshot = SnapshotId::new(payload.snapshot_id);
    let result = state
        .update_record_if_unfrozen(move |record| {
            let snapshot_sha = state_for_resolve
                .resolve_snapshot(Some(requested_snapshot))
                .map_err(|mismatch| PublishCommentError::SnapshotMismatch(mismatch.message))?
                .0
                .head_sha
                .clone();
            record
                .publish(&comment_id, snapshot_sha)
                .map_err(PublishCommentError::Record)
        })
        .await;
    match result {
        Ok(published) => Json(published).into_response(),
        Err(RecordUpdateError::BranchFrozen) => branch_frozen_response(),
        Err(RecordUpdateError::Store(message)) => {
            error_response(StatusCode::INTERNAL_SERVER_ERROR, "store_error", message)
        }
        Err(RecordUpdateError::Mutation(PublishCommentError::SnapshotMismatch(message))) => {
            conflict_response("snapshot_mismatch", message)
        }
        Err(RecordUpdateError::Mutation(PublishCommentError::Record(err))) => {
            record_mutation_response(err, "Published comments cannot be modified.")
        }
    }
}

pub(super) async fn resolve_comment(
    State(state): State<Arc<ReviewAppState>>,
    AxumPath(id): AxumPath<String>,
    payload: Result<Json<ResolveCommentRequest>, JsonRejection>,
) -> Response {
    let payload = match decode_comment_json(payload) {
        Ok(value) => value,
        Err(response) => return *response,
    };
    let comment_id = match parse_comment_id(id) {
        Ok(id) => id,
        Err(response) => return *response,
    };
    let result = state
        .update_record_if_unfrozen(move |record| {
            record.set_comment_resolved(&comment_id, payload.resolved)
        })
        .await;
    match result {
        Ok(comment) => Json(comment).into_response(),
        Err(RecordUpdateError::BranchFrozen) => branch_frozen_response(),
        Err(RecordUpdateError::Store(message)) => {
            error_response(StatusCode::INTERNAL_SERVER_ERROR, "store_error", message)
        }
        Err(RecordUpdateError::Mutation(err)) => {
            record_mutation_response(err, "Published comments cannot be modified.")
        }
    }
}

pub(super) async fn publish_all_comments(
    State(state): State<Arc<ReviewAppState>>,
    payload: Result<Json<PublishCommentRequest>, JsonRejection>,
) -> Response {
    let payload = match decode_comment_json(payload) {
        Ok(value) => value,
        Err(response) => return *response,
    };
    let state_for_resolve = state.clone();
    let requested_snapshot = SnapshotId::new(payload.snapshot_id);
    let result = state
        .update_record_if_unfrozen(move |record| {
            let outcome = match state_for_resolve.resolve_snapshot(Some(requested_snapshot)) {
                Ok((snapshot, _)) => {
                    let published = record.publish_all(snapshot.head_sha.clone());
                    let should_persist = !published.is_empty();
                    (Ok(published), should_persist)
                }
                Err(mismatch) => (Err(mismatch.message), false),
            };
            Ok::<_, Infallible>(outcome)
        })
        .await;
    match result {
        Ok(Ok(published)) => Json(PublishAllResponse { published }).into_response(),
        Ok(Err(message)) => conflict_response("snapshot_mismatch", message),
        Err(RecordUpdateError::BranchFrozen) => branch_frozen_response(),
        Err(RecordUpdateError::Store(message)) => {
            error_response(StatusCode::INTERNAL_SERVER_ERROR, "store_error", message)
        }
        Err(RecordUpdateError::Mutation(never)) => match never {},
    }
}

#[cfg(test)]
#[path = "comments_tests/mod.rs"]
mod tests;
