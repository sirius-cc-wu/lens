use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::Path,
    sync::Arc,
};

use axum::{
    extract::{rejection::JsonRejection, Path as AxumPath, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::{
    containment,
    sections::MarkdownSection,
    snapshot::{load_cached_file_entry, CachedFileEntry, ReviewSnapshot},
    state::{ReviewAppState, ReviewEvent},
    types::{
        Anchor, CommentBody, CommentId, CommentState, CommitSha, LineRange, ReviewComment,
        ReviewRecord, Severity, SnapshotId, WorktreeRoot,
    },
    views::{
        conflict_response, error_response, lookup_snapshot_for_view, resolve_entry_for_view,
        ResolveEntryError, SnapshotLookup,
    },
};
use crate::target::{document_kind, DocumentKind};

#[derive(Debug, Deserialize)]
pub(super) struct CreateCommentRequest {
    anchor: Anchor,
    severity: Severity,
    body: String,
    snapshot_id: u64,
}

#[derive(Debug, Deserialize)]
pub(super) struct UpdateCommentRequest {
    body: Option<String>,
    severity: Option<Severity>,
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

pub(crate) enum FileAnchorState<'a> {
    Text {
        content: &'a str,
        sections: Option<&'a [MarkdownSection]>,
    },
    Binary,
    Oversized,
    MissingOrUnauthorized,
    UnreadableExisting,
}

pub(crate) fn normalize_newlines(text: &str) -> String {
    text.replace("\r\n", "\n")
}

pub(crate) fn split_normalized_lines(normalized: &str) -> Vec<&str> {
    let trimmed = normalized.strip_suffix('\n').unwrap_or(normalized);
    if trimmed.is_empty() {
        if normalized.is_empty() {
            Vec::new()
        } else {
            vec![""]
        }
    } else {
        trimmed.split('\n').collect()
    }
}

pub(crate) fn hash_sha256_hex(text: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(text.as_bytes());
    format!("{:x}", hasher.finalize())
}

fn line_slice_hash_and_snippet(
    content: &str,
    range: LineRange,
) -> Result<(String, String), String> {
    let normalized = normalize_newlines(content);
    let lines = split_normalized_lines(&normalized);
    range
        .check_bounds(lines.len())
        .map_err(|err| err.to_string())?;
    let start = range.start_line().get() - 1;
    let end = range.end_line().get();
    let snippet = lines[start..end].join("\n");
    let hash = hash_sha256_hex(&snippet);
    Ok((hash, snippet))
}

pub(crate) fn evaluate_comment_orphaned(
    comment: &ReviewComment,
    file_state: FileAnchorState<'_>,
) -> bool {
    match file_state {
        FileAnchorState::UnreadableExisting => comment.orphaned,
        FileAnchorState::MissingOrUnauthorized => true,
        FileAnchorState::Binary | FileAnchorState::Oversized => {
            !matches!(comment.anchor, Anchor::File { .. })
        }
        FileAnchorState::Text { content, sections } => match &comment.anchor {
            Anchor::File { .. } => false,
            Anchor::Section {
                heading_path,
                occurrence,
                ..
            } => {
                let Some(sections) = sections else {
                    return true;
                };
                let Some(section) = sections.iter().find(|section| {
                    &section.key.heading_path == heading_path
                        && section.key.occurrence == *occurrence
                }) else {
                    return true;
                };
                comment.anchor_hash.as_deref() != Some(section.hash.as_str())
            }
            Anchor::Lines { range, .. } => match line_slice_hash_and_snippet(content, *range) {
                Ok((hash, _)) => comment.anchor_hash.as_deref() != Some(hash.as_str()),
                Err(_) => true,
            },
        },
    }
}

pub(crate) fn collect_uncached_comment_paths(
    record: &ReviewRecord,
    snapshot: &ReviewSnapshot,
) -> Vec<String> {
    let mut paths: Vec<String> = record
        .comments
        .iter()
        .map(|comment| comment.anchor.path())
        .filter(|path| {
            !snapshot.deleted_paths.contains(*path) && snapshot.file_entry(path).is_none()
        })
        .map(str::to_owned)
        .collect();
    paths.sort();
    paths.dedup();
    paths
}

fn load_comment_entries_for_paths(
    worktree: &WorktreeRoot,
    tracked_paths: &HashSet<String>,
    visible_untracked_paths: &HashSet<String>,
    paths: &[String],
) -> HashMap<String, Option<CachedFileEntry>> {
    paths
        .iter()
        .map(|path| {
            let entry =
                load_cached_file_entry(worktree, path, tracked_paths, visible_untracked_paths);
            (path.clone(), entry)
        })
        .collect()
}

pub(crate) fn load_uncached_comment_entries(
    snapshot: &ReviewSnapshot,
    paths: &[String],
) -> HashMap<String, Option<CachedFileEntry>> {
    load_comment_entries_for_paths(
        &snapshot.worktree,
        &snapshot.tracked_paths,
        &snapshot.visible_untracked_paths,
        paths,
    )
}

fn cached_entry_anchor_state(entry: Option<&CachedFileEntry>) -> FileAnchorState<'_> {
    match entry {
        None | Some(CachedFileEntry::Deleted) => FileAnchorState::MissingOrUnauthorized,
        Some(CachedFileEntry::Binary { .. }) => FileAnchorState::Binary,
        Some(CachedFileEntry::Oversized { .. }) => FileAnchorState::Oversized,
        Some(CachedFileEntry::Text {
            content, sections, ..
        }) => FileAnchorState::Text {
            content,
            sections: sections.as_deref(),
        },
    }
}

pub(crate) fn recompute_orphaned_comments_with_extra(
    record: &mut ReviewRecord,
    snapshot: &ReviewSnapshot,
    extra: &HashMap<String, Option<CachedFileEntry>>,
) -> bool {
    let mut changed = false;
    let mut updated_orders: BTreeMap<String, Vec<super::types::SectionKey>> = BTreeMap::new();

    for comment in &mut record.comments {
        let path = comment.anchor.path();
        let entry = if snapshot.deleted_paths.contains(path) {
            None
        } else if let Some(cached) = snapshot.file_entry(path) {
            Some(cached)
        } else {
            extra.get(path).and_then(Option::as_ref)
        };
        if let Some(CachedFileEntry::Text {
            sections: Some(sections),
            ..
        }) = entry
        {
            if !snapshot.changed_contents.contains_key(path) {
                updated_orders
                    .entry(path.to_owned())
                    .or_insert_with(|| sections.iter().map(|s| s.key.clone()).collect());
            }
        }
        let next_orphaned = evaluate_comment_orphaned(comment, cached_entry_anchor_state(entry));
        if comment.orphaned != next_orphaned {
            comment.orphaned = next_orphaned;
            changed = true;
        }
    }

    for (path, order) in updated_orders {
        if record.section_orders.get(&path) != Some(&order) {
            record.section_orders.insert(path, order);
            changed = true;
        }
    }

    changed
}

pub(crate) fn recompute_orphaned_comments_for_snapshot(
    record: &mut ReviewRecord,
    snapshot: &ReviewSnapshot,
) -> bool {
    let missing_paths = collect_uncached_comment_paths(record, snapshot);
    let extra = load_uncached_comment_entries(snapshot, &missing_paths);
    recompute_orphaned_comments_with_extra(record, snapshot, &extra)
}

fn is_branch_frozen(state: &ReviewAppState) -> bool {
    state
        .context
        .read()
        .expect("context state lock should not poison")
        .branch_frozen
}

fn branch_frozen_response() -> Response {
    conflict_response(
        "branch_changed",
        "Branch changed; reload review context before modifying comments.".to_owned(),
    )
}

fn lookup_snapshot_head_sha(
    state: &ReviewAppState,
    snapshot_id: u64,
) -> Result<CommitSha, Box<Response>> {
    let cache = state
        .snapshots
        .read()
        .expect("snapshot cache lock should not poison");
    let active_branch = cache.head().branch.clone();
    let requested = SnapshotId::new(snapshot_id);
    cache
        .get_for_branch(requested, &active_branch)
        .map(|snapshot| snapshot.head_sha.clone())
        .ok_or_else(|| {
            Box::new(conflict_response(
                "snapshot_mismatch",
                format!("Requested snapshot_id '{snapshot_id}' is unavailable for branch '{active_branch}'."),
            ))
        })
}

fn compute_anchor_metadata(
    path: &str,
    anchor: &Anchor,
    entry: &CachedFileEntry,
) -> Result<(Option<String>, Option<String>), Box<Response>> {
    let is_markdown = matches!(document_kind(Path::new(path)), Some(DocumentKind::Markdown));
    match (is_markdown, anchor, entry) {
        (
            true,
            Anchor::Section {
                heading_path,
                occurrence,
                ..
            },
            CachedFileEntry::Text {
                sections: Some(sections),
                ..
            },
        ) => {
            let Some(section) = sections.iter().find(|section| {
                &section.key.heading_path == heading_path && section.key.occurrence == *occurrence
            }) else {
                return Err(Box::new(error_response(
                    StatusCode::BAD_REQUEST,
                    "unknown_section",
                    "Requested section key does not exist in this snapshot.".to_owned(),
                )));
            };
            Ok((Some(section.hash.clone()), Some(section.snippet.clone())))
        }
        (true, Anchor::Section { .. }, _) => Err(Box::new(error_response(
            StatusCode::BAD_REQUEST,
            "invalid_anchor",
            "Deleted, oversized, or binary files cannot be commented on.".to_owned(),
        ))),
        (true, Anchor::Lines { .. } | Anchor::File { .. }, _) => Err(Box::new(error_response(
            StatusCode::BAD_REQUEST,
            "invalid_anchor",
            "Markdown files only support section anchors.".to_owned(),
        ))),
        (false, Anchor::Section { .. }, _) => Err(Box::new(error_response(
            StatusCode::BAD_REQUEST,
            "invalid_anchor",
            "Section anchors are only supported on Markdown files.".to_owned(),
        ))),
        (false, Anchor::Lines { range, .. }, CachedFileEntry::Text { content, .. }) => {
            match line_slice_hash_and_snippet(content, *range) {
                Ok((hash, snippet)) => Ok((Some(hash), Some(snippet))),
                Err(message) => Err(Box::new(error_response(
                    StatusCode::BAD_REQUEST,
                    "invalid_line_range",
                    message,
                ))),
            }
        }
        (false, Anchor::Lines { .. }, _) => Err(Box::new(error_response(
            StatusCode::BAD_REQUEST,
            "invalid_anchor",
            "Line comments require a non-deleted, non-oversized UTF-8 text file.".to_owned(),
        ))),
        (false, Anchor::File { .. }, CachedFileEntry::Text { .. }) => Ok((None, None)),
        (false, Anchor::File { .. }, _) => Err(Box::new(error_response(
            StatusCode::BAD_REQUEST,
            "invalid_anchor",
            "File comments require a non-deleted, non-oversized UTF-8 text file.".to_owned(),
        ))),
    }
}

pub(super) async fn list_comments(State(state): State<Arc<ReviewAppState>>) -> Response {
    let comments = state
        .record
        .read()
        .expect("record lock should not poison")
        .comments
        .clone();
    Json(comments).into_response()
}

pub(super) async fn create_comment(
    State(state): State<Arc<ReviewAppState>>,
    payload: Result<Json<CreateCommentRequest>, JsonRejection>,
) -> Response {
    let Json(payload) = match payload {
        Ok(json) => json,
        Err(rejection) => {
            return error_response(
                StatusCode::BAD_REQUEST,
                "invalid_comment",
                rejection.body_text(),
            );
        }
    };
    let _guard = state.record_lock.lock().await;
    if is_branch_frozen(&state) {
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
    let raw_id = payload.snapshot_id.to_string();
    let meta = match lookup_snapshot_for_view(&state, Some(&raw_id), &path) {
        SnapshotLookup::Found(meta) => meta,
        SnapshotLookup::Missing(message) => {
            return conflict_response("snapshot_mismatch", message);
        }
    };
    let entry = if meta.deleted {
        CachedFileEntry::Deleted
    } else {
        match resolve_entry_for_view(&state, &meta, &path).await {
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
        Err(response) => return *response,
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

    let head_section_order = if meta.is_head {
        match &entry {
            CachedFileEntry::Text {
                sections: Some(sections),
                ..
            } => Some(sections.iter().map(|s| s.key.clone()).collect()),
            _ => None,
        }
    } else {
        enum HeadLookup {
            Deleted,
            Cached(CachedFileEntry),
            Uncached {
                worktree: WorktreeRoot,
                tracked_paths: HashSet<String>,
                visible_untracked_paths: HashSet<String>,
            },
        }
        let head_lookup = {
            let cache = state
                .snapshots
                .read()
                .expect("snapshot cache lock should not poison");
            let head = cache.head();
            if head.deleted_paths.contains(&path) {
                HeadLookup::Deleted
            } else if let Some(cached) = head.file_entry(&path) {
                HeadLookup::Cached(cached.clone())
            } else {
                HeadLookup::Uncached {
                    worktree: head.worktree.clone(),
                    tracked_paths: head.tracked_paths.clone(),
                    visible_untracked_paths: head.visible_untracked_paths.clone(),
                }
            }
        };
        let head_entry = match head_lookup {
            HeadLookup::Deleted => None,
            HeadLookup::Cached(cached) => Some(cached),
            HeadLookup::Uncached {
                worktree,
                tracked_paths,
                visible_untracked_paths,
            } => {
                let path_for_load = path.clone();
                tokio::task::spawn_blocking(move || {
                    let paths = [path_for_load.clone()];
                    load_comment_entries_for_paths(
                        &worktree,
                        &tracked_paths,
                        &visible_untracked_paths,
                        &paths,
                    )
                    .remove(&path_for_load)
                    .flatten()
                })
                .await
                .ok()
                .flatten()
            }
        };
        comment.orphaned =
            evaluate_comment_orphaned(&comment, cached_entry_anchor_state(head_entry.as_ref()));
        match &head_entry {
            Some(CachedFileEntry::Text {
                sections: Some(sections),
                ..
            }) => Some(sections.iter().map(|s| s.key.clone()).collect()),
            _ => None,
        }
    };

    let mut next_record = state
        .record
        .read()
        .expect("record lock should not poison")
        .clone();
    next_record.comments.push(comment.clone());
    if let Some(order) = head_section_order {
        next_record.section_orders.insert(path, order);
    }
    if let Err(err) = state.store.save(&state.worktree, &next_record).await {
        return error_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            "store_error",
            err.to_string(),
        );
    }
    *state.record.write().expect("record lock should not poison") = next_record;
    let _ = state.events_tx.send(ReviewEvent::StateSynced);

    (StatusCode::CREATED, Json(comment)).into_response()
}

pub(super) async fn update_comment(
    State(state): State<Arc<ReviewAppState>>,
    AxumPath(id): AxumPath<String>,
    payload: Result<Json<UpdateCommentRequest>, JsonRejection>,
) -> Response {
    let Json(payload) = match payload {
        Ok(json) => json,
        Err(rejection) => {
            return error_response(
                StatusCode::BAD_REQUEST,
                "invalid_comment",
                rejection.body_text(),
            );
        }
    };
    let _guard = state.record_lock.lock().await;
    if is_branch_frozen(&state) {
        return branch_frozen_response();
    }
    let Ok(comment_id) = CommentId::new(id) else {
        return error_response(
            StatusCode::NOT_FOUND,
            "not_found",
            "Comment not found.".to_owned(),
        );
    };
    let mut next_record = state
        .record
        .read()
        .expect("record lock should not poison")
        .clone();
    let Some(comment) = next_record
        .comments
        .iter_mut()
        .find(|comment| comment.id == comment_id)
    else {
        return error_response(
            StatusCode::NOT_FOUND,
            "not_found",
            "Comment not found.".to_owned(),
        );
    };
    if !matches!(comment.state, CommentState::Draft) {
        return conflict_response(
            "comment_published",
            "Published comments cannot be edited.".to_owned(),
        );
    }
    if payload.body.is_none() && payload.severity.is_none() {
        return error_response(
            StatusCode::BAD_REQUEST,
            "empty_update",
            "Provide at least one of body or severity to update.".to_owned(),
        );
    }
    if let Some(raw_body) = payload.body {
        match CommentBody::new(&raw_body) {
            Ok(body) => comment.body = body,
            Err(err) => {
                return error_response(StatusCode::BAD_REQUEST, "invalid_body", err.to_string());
            }
        }
    }
    if let Some(severity) = payload.severity {
        comment.severity = severity;
    }
    let updated = comment.clone();
    if let Err(err) = state.store.save(&state.worktree, &next_record).await {
        return error_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            "store_error",
            err.to_string(),
        );
    }
    *state.record.write().expect("record lock should not poison") = next_record;
    let _ = state.events_tx.send(ReviewEvent::StateSynced);

    Json(updated).into_response()
}

pub(super) async fn delete_comment(
    State(state): State<Arc<ReviewAppState>>,
    AxumPath(id): AxumPath<String>,
) -> Response {
    let _guard = state.record_lock.lock().await;
    if is_branch_frozen(&state) {
        return branch_frozen_response();
    }
    let Ok(comment_id) = CommentId::new(id) else {
        return error_response(
            StatusCode::NOT_FOUND,
            "not_found",
            "Comment not found.".to_owned(),
        );
    };
    let mut next_record = state
        .record
        .read()
        .expect("record lock should not poison")
        .clone();
    let Some(index) = next_record
        .comments
        .iter()
        .position(|comment| comment.id == comment_id)
    else {
        return error_response(
            StatusCode::NOT_FOUND,
            "not_found",
            "Comment not found.".to_owned(),
        );
    };
    if !matches!(next_record.comments[index].state, CommentState::Draft) {
        return conflict_response(
            "comment_published",
            "Published comments cannot be deleted.".to_owned(),
        );
    }
    next_record.comments.remove(index);
    if let Err(err) = state.store.save(&state.worktree, &next_record).await {
        return error_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            "store_error",
            err.to_string(),
        );
    }
    *state.record.write().expect("record lock should not poison") = next_record;
    let _ = state.events_tx.send(ReviewEvent::StateSynced);

    Json(DeleteCommentResponse {
        deleted: comment_id.as_str().to_owned(),
    })
    .into_response()
}

pub(super) async fn publish_comment(
    State(state): State<Arc<ReviewAppState>>,
    AxumPath(id): AxumPath<String>,
    payload: Result<Json<PublishCommentRequest>, JsonRejection>,
) -> Response {
    let Json(payload) = match payload {
        Ok(json) => json,
        Err(rejection) => {
            return error_response(
                StatusCode::BAD_REQUEST,
                "invalid_comment",
                rejection.body_text(),
            );
        }
    };
    let _guard = state.record_lock.lock().await;
    if is_branch_frozen(&state) {
        return branch_frozen_response();
    }
    let Ok(comment_id) = CommentId::new(id) else {
        return error_response(
            StatusCode::NOT_FOUND,
            "not_found",
            "Comment not found.".to_owned(),
        );
    };
    let snapshot_sha = match lookup_snapshot_head_sha(&state, payload.snapshot_id) {
        Ok(sha) => sha,
        Err(response) => return *response,
    };
    let mut next_record = state
        .record
        .read()
        .expect("record lock should not poison")
        .clone();
    let Some(comment) = next_record
        .comments
        .iter_mut()
        .find(|comment| comment.id == comment_id)
    else {
        return error_response(
            StatusCode::NOT_FOUND,
            "not_found",
            "Comment not found.".to_owned(),
        );
    };
    if matches!(comment.state, CommentState::Published { .. }) {
        return Json(comment.clone()).into_response();
    }
    comment.state = CommentState::Published { snapshot_sha };
    let published = comment.clone();
    if let Err(err) = state.store.save(&state.worktree, &next_record).await {
        return error_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            "store_error",
            err.to_string(),
        );
    }
    *state.record.write().expect("record lock should not poison") = next_record;
    let _ = state.events_tx.send(ReviewEvent::StateSynced);

    Json(published).into_response()
}

pub(super) async fn publish_all_comments(
    State(state): State<Arc<ReviewAppState>>,
    payload: Result<Json<PublishCommentRequest>, JsonRejection>,
) -> Response {
    let Json(payload) = match payload {
        Ok(json) => json,
        Err(rejection) => {
            return error_response(
                StatusCode::BAD_REQUEST,
                "invalid_comment",
                rejection.body_text(),
            );
        }
    };
    let _guard = state.record_lock.lock().await;
    if is_branch_frozen(&state) {
        return branch_frozen_response();
    }
    let snapshot_sha = match lookup_snapshot_head_sha(&state, payload.snapshot_id) {
        Ok(sha) => sha,
        Err(response) => return *response,
    };
    let mut next_record = state
        .record
        .read()
        .expect("record lock should not poison")
        .clone();
    let mut published = Vec::new();
    for comment in &mut next_record.comments {
        if matches!(comment.state, CommentState::Draft) {
            comment.state = CommentState::Published {
                snapshot_sha: snapshot_sha.clone(),
            };
            published.push(comment.clone());
        }
    }
    if !published.is_empty() {
        if let Err(err) = state.store.save(&state.worktree, &next_record).await {
            return error_response(
                StatusCode::INTERNAL_SERVER_ERROR,
                "store_error",
                err.to_string(),
            );
        }
        *state.record.write().expect("record lock should not poison") = next_record;
        let _ = state.events_tx.send(ReviewEvent::StateSynced);
    }

    Json(PublishAllResponse { published }).into_response()
}

#[cfg(test)]
#[path = "comments_tests/mod.rs"]
mod tests;
