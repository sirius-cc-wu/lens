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
mod tests {
    use std::{
        collections::HashMap,
        fs,
        future::Future,
        path::{Path, PathBuf},
        pin::Pin,
        sync::{
            atomic::{AtomicBool, Ordering},
            Arc, Mutex,
        },
    };

    use axum::{
        body::{Body, HttpBody},
        http::{header, Request, StatusCode},
    };
    use serde_json::{json, Value};
    use tokio::sync::watch as tokio_watch;
    use tower::ServiceExt;

    use super::*;
    use crate::{
        review::{
            git::GitError,
            routes::router,
            snapshot::build_review_snapshot,
            store::StoreError,
            types::{BranchKey, ChangedFile, FileStatus, WorktreeRoot, MAX_SNIPPET_CHARS},
            ClockPort, GitPort, ReviewStorePort, WorktreeIdentity, WorktreeSnapshot,
        },
        viewer::renderer_client,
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
        records: Mutex<HashMap<String, ReviewRecord>>,
        fail_save: AtomicBool,
    }

    impl MemoryStore {
        fn new() -> Self {
            Self {
                records: Mutex::new(HashMap::new()),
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

    struct FixedClock;

    impl ClockPort for FixedClock {
        fn now_rfc3339(&self) -> String {
            "2026-12-26T01:02:03Z".to_owned()
        }
    }

    struct Fixture {
        root: PathBuf,
        worktree: WorktreeRoot,
    }

    impl Fixture {
        fn new(name: &str) -> Self {
            let root = std::env::temp_dir().join(format!(
                "lens-review-comments-{}-{name}",
                std::process::id()
            ));
            let _ = fs::remove_dir_all(&root);
            fs::create_dir_all(&root).unwrap();
            let worktree = WorktreeRoot::new(root.clone()).unwrap();
            Self { root, worktree }
        }

        fn write(&self, rel: &str, data: &[u8]) {
            let path = self.worktree.as_path().join(rel);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, data).unwrap();
        }

        fn snapshot(
            &self,
            tracked: Vec<&str>,
            changed: Vec<ChangedFile>,
            head_char: char,
        ) -> WorktreeSnapshot {
            WorktreeSnapshot {
                worktree: self.worktree.clone(),
                git_common_dir: self.worktree.as_path().join(".git"),
                branch: BranchKey::named("refs/heads/main").unwrap(),
                base: "origin/main".to_owned(),
                head_sha: CommitSha::new(head_char.to_string().repeat(40)).unwrap(),
                tracked_paths: tracked.into_iter().map(str::to_owned).collect(),
                visible_untracked_paths: std::collections::HashSet::new(),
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
            Arc::new(FixedClock),
            None,
            initial,
            record,
            TEST_TOKEN.to_owned(),
            renderer_client().unwrap(),
            "http://127.0.0.1:1".to_owned(),
            shutdown_rx,
        ));
        (state, store, shutdown_tx)
    }

    fn req(method: &str, uri: &str, body: Option<Value>) -> Request<Body> {
        let mut builder = Request::builder()
            .method(method)
            .uri(uri)
            .header("X-Lens-Token", TEST_TOKEN);
        let body = match body {
            Some(value) => {
                builder = builder.header(header::CONTENT_TYPE, "application/json");
                Body::from(value.to_string())
            }
            None => Body::empty(),
        };
        builder.body(body).unwrap()
    }

    async fn response_json(response: Response) -> Value {
        let mut body = response.into_body();
        let mut bytes = Vec::new();
        while let Some(chunk) = body.data().await {
            bytes.extend_from_slice(&chunk.unwrap());
        }
        serde_json::from_slice(&bytes).unwrap()
    }

    #[test]
    fn split_normalized_lines_then_handles_empty_trailing_newline_and_crlf() {
        assert_eq!(
            split_normalized_lines(&normalize_newlines("")),
            Vec::<&str>::new()
        );
        assert_eq!(split_normalized_lines(&normalize_newlines("\n")), vec![""]);
        assert_eq!(
            split_normalized_lines(&normalize_newlines("a\n")),
            vec!["a"]
        );
        assert_eq!(
            split_normalized_lines(&normalize_newlines("a\nb")),
            vec!["a", "b"]
        );
        assert_eq!(
            split_normalized_lines(&normalize_newlines("a\nb\n")),
            vec!["a", "b"]
        );
        assert_eq!(
            split_normalized_lines(&normalize_newlines("a\r\nb\r\n")),
            vec!["a", "b"]
        );
    }

    #[tokio::test]
    async fn comment_crud_and_publish_lifecycle_then_creates_edits_deletes_and_publishes_idempotently(
    ) {
        let f = Fixture::new("crud");
        f.write("docs/auth.md", b"# One\nFirst body.\n# Two\nSecond body.\n");
        f.write("lib/auth.rs", b"fn one() {}\r\nfn two() {}\r\n");
        let ws = f.snapshot(
            vec!["docs/auth.md", "lib/auth.rs"],
            vec![
                ChangedFile {
                    path: "docs/auth.md".to_owned(),
                    status: FileStatus::Modified,
                },
                ChangedFile {
                    path: "lib/auth.rs".to_owned(),
                    status: FileStatus::Modified,
                },
            ],
            'a',
        );
        let (state, _store, _tx) = build_state(ws);
        let app = router(state.clone());

        let create_sec = app
            .clone()
            .oneshot(req(
                "POST",
                "/review/comments",
                Some(json!({
                    "anchor": { "kind": "section", "path": "docs/auth.md", "heading_path": ["Two"], "occurrence": 0 },
                    "severity": "Blocker",
                    "body": "  clarify auth  ",
                    "snapshot_id": 1
                })),
            ))
            .await
            .unwrap();
        assert_eq!(create_sec.status(), StatusCode::CREATED);
        let sec = response_json(create_sec).await;
        let sec_id = sec["id"].as_str().unwrap().to_owned();
        assert_eq!(sec["state"], "draft");
        assert_eq!(sec["body"], "clarify auth");
        assert_eq!(sec["created_at"], "2026-12-26T01:02:03Z");
        assert!(sec["snapshot_sha"].is_null());
        assert_eq!(sec["orphaned"], false);

        let create_lines = app
            .clone()
            .oneshot(req(
                "POST",
                "/review/comments",
                Some(json!({
                    "anchor": { "kind": "lines", "path": "lib/auth.rs", "start_line": 1, "end_line": 2 },
                    "severity": "Question",
                    "body": "check lines",
                    "snapshot_id": 1
                })),
            ))
            .await
            .unwrap();
        assert_eq!(create_lines.status(), StatusCode::CREATED);
        let lines = response_json(create_lines).await;
        let lines_id = lines["id"].as_str().unwrap().to_owned();
        assert_eq!(lines["snippet"], "fn one() {}\nfn two() {}");
        assert_eq!(
            lines["anchor_hash"].as_str().unwrap(),
            hash_sha256_hex("fn one() {}\nfn two() {}")
        );

        let patch = app
            .clone()
            .oneshot(req(
                "PATCH",
                &format!("/review/comments/{sec_id}"),
                Some(json!({ "body": "updated text", "severity": "Nit" })),
            ))
            .await
            .unwrap();
        assert_eq!(patch.status(), StatusCode::OK);
        let patched = response_json(patch).await;
        assert_eq!(patched["body"], "updated text");
        assert_eq!(patched["severity"], "Nit");

        let pub1 = app
            .clone()
            .oneshot(req(
                "POST",
                &format!("/review/comments/{sec_id}/publish"),
                Some(json!({ "snapshot_id": 1 })),
            ))
            .await
            .unwrap();
        assert_eq!(pub1.status(), StatusCode::OK);
        let published = response_json(pub1).await;
        assert_eq!(published["state"], "published");
        assert_eq!(published["snapshot_sha"], "a".repeat(40));

        let next_ws = f.snapshot(
            vec!["docs/auth.md", "lib/auth.rs"],
            vec![ChangedFile {
                path: "docs/auth.md".to_owned(),
                status: FileStatus::Modified,
            }],
            'b',
        );
        state
            .snapshots
            .write()
            .unwrap()
            .insert(build_review_snapshot(SnapshotId::new(2), next_ws));

        let pub2 = app
            .clone()
            .oneshot(req(
                "POST",
                &format!("/review/comments/{sec_id}/publish"),
                Some(json!({ "snapshot_id": 2 })),
            ))
            .await
            .unwrap();
        assert_eq!(pub2.status(), StatusCode::OK);
        let republished = response_json(pub2).await;
        assert_eq!(republished["snapshot_sha"], "a".repeat(40));
        assert_eq!(republished["snippet"], published["snippet"]);

        let edit_pub = app
            .clone()
            .oneshot(req(
                "PATCH",
                &format!("/review/comments/{sec_id}"),
                Some(json!({ "body": "nope" })),
            ))
            .await
            .unwrap();
        assert_eq!(edit_pub.status(), StatusCode::CONFLICT);

        let del_pub = app
            .clone()
            .oneshot(req("DELETE", &format!("/review/comments/{sec_id}"), None))
            .await
            .unwrap();
        assert_eq!(del_pub.status(), StatusCode::CONFLICT);

        let del_draft = app
            .clone()
            .oneshot(req("DELETE", &format!("/review/comments/{lines_id}"), None))
            .await
            .unwrap();
        assert_eq!(del_draft.status(), StatusCode::OK);
        assert_eq!(response_json(del_draft).await["deleted"], lines_id);

        let listed = app
            .oneshot(req("GET", "/review/comments", None))
            .await
            .unwrap();
        assert_eq!(listed.status(), StatusCode::OK);
        assert_eq!(response_json(listed).await.as_array().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn invalid_comment_payloads_and_paths_then_return_400_404_and_409() {
        let f = Fixture::new("validation");
        f.write("docs/spec.md", b"# Alpha\nBody\n");
        f.write("src/empty.rs", b"");
        f.write("src/code.rs", b"line 1\nline 2\n");
        f.write("src/diagram.puml", b"@startuml\nA -> B\n@enduml\n");
        f.write("src/blob.bin", &[0u8, 1, 2]);
        let ws = f.snapshot(
            vec![
                "docs/spec.md",
                "src/empty.rs",
                "src/code.rs",
                "src/diagram.puml",
                "src/blob.bin",
                "docs/gone.md",
            ],
            vec![ChangedFile {
                path: "docs/gone.md".to_owned(),
                status: FileStatus::Deleted,
            }],
            'a',
        );
        let (state, _store, _tx) = build_state(ws);
        let app = router(state.clone());

        let bad_cases = vec![
            json!({ "anchor": { "kind": "section", "path": "docs/spec.md", "heading_path": ["Alpha"], "occurrence": 0 }, "severity": "Blocker", "body": "   ", "snapshot_id": 1 }),
            json!({ "anchor": { "kind": "section", "path": "docs/spec.md", "heading_path": ["Alpha"], "occurrence": 0 }, "severity": "Critical", "body": "ok", "snapshot_id": 1 }),
            json!({ "anchor": { "kind": "lines", "path": "docs/spec.md", "start_line": 1, "end_line": 1 }, "severity": "Nit", "body": "ok", "snapshot_id": 1 }),
            json!({ "anchor": { "kind": "file", "path": "docs/spec.md" }, "severity": "Nit", "body": "ok", "snapshot_id": 1 }),
            json!({ "anchor": { "kind": "section", "path": "src/code.rs", "heading_path": ["A"], "occurrence": 0 }, "severity": "Nit", "body": "ok", "snapshot_id": 1 }),
            json!({ "anchor": { "kind": "section", "path": "docs/spec.md", "heading_path": ["Missing"], "occurrence": 0 }, "severity": "Nit", "body": "ok", "snapshot_id": 1 }),
            json!({ "anchor": { "kind": "lines", "path": "src/code.rs", "start_line": 0, "end_line": 1 }, "severity": "Nit", "body": "ok", "snapshot_id": 1 }),
            json!({ "anchor": { "kind": "lines", "path": "src/code.rs", "start_line": 2, "end_line": 1 }, "severity": "Nit", "body": "ok", "snapshot_id": 1 }),
            json!({ "anchor": { "kind": "lines", "path": "src/code.rs", "start_line": 1, "end_line": 5 }, "severity": "Nit", "body": "ok", "snapshot_id": 1 }),
            json!({ "anchor": { "kind": "lines", "path": "src/empty.rs", "start_line": 1, "end_line": 1 }, "severity": "Nit", "body": "ok", "snapshot_id": 1 }),
            json!({ "anchor": { "kind": "lines", "path": "src/blob.bin", "start_line": 1, "end_line": 1 }, "severity": "Nit", "body": "ok", "snapshot_id": 1 }),
            json!({ "anchor": { "kind": "file", "path": "src/blob.bin" }, "severity": "Nit", "body": "ok", "snapshot_id": 1 }),
            json!({ "anchor": { "kind": "section", "path": "docs/gone.md", "heading_path": ["A"], "occurrence": 0 }, "severity": "Nit", "body": "ok", "snapshot_id": 1 }),
        ];
        for body in bad_cases {
            let res = app
                .clone()
                .oneshot(req("POST", "/review/comments", Some(body.clone())))
                .await
                .unwrap();
            assert_eq!(
                res.status(),
                StatusCode::BAD_REQUEST,
                "expected 400 for {body}"
            );
        }

        let puml_lines = app
            .clone()
            .oneshot(req(
                "POST",
                "/review/comments",
                Some(json!({
                    "anchor": { "kind": "lines", "path": "src/diagram.puml", "start_line": 1, "end_line": 2 },
                    "severity": "Question",
                    "body": "check sequence",
                    "snapshot_id": 1
                })),
            ))
            .await
            .unwrap();
        assert_eq!(puml_lines.status(), StatusCode::CREATED);

        for bad_path in ["../outside.md", ".git/config", "docs/unknown.md"] {
            let res = app
                .clone()
                .oneshot(req(
                    "POST",
                    "/review/comments",
                    Some(json!({
                        "anchor": { "kind": "file", "path": bad_path },
                        "severity": "Nit",
                        "body": "ok",
                        "snapshot_id": 1
                    })),
                ))
                .await
                .unwrap();
            assert_eq!(
                res.status(),
                StatusCode::NOT_FOUND,
                "expected 404 for {bad_path}"
            );
        }

        let unknown_id = app
            .clone()
            .oneshot(req(
                "PATCH",
                "/review/comments/deadbeef",
                Some(json!({ "body": "ok" })),
            ))
            .await
            .unwrap();
        assert_eq!(unknown_id.status(), StatusCode::NOT_FOUND);

        let mismatch = app
            .clone()
            .oneshot(req(
                "POST",
                "/review/comments",
                Some(json!({
                    "anchor": { "kind": "file", "path": "src/code.rs" },
                    "severity": "Nit",
                    "body": "ok",
                    "snapshot_id": 99
                })),
            ))
            .await
            .unwrap();
        assert_eq!(mismatch.status(), StatusCode::CONFLICT);
        assert_eq!(response_json(mismatch).await["error"], "snapshot_mismatch");

        state.context.write().unwrap().branch_frozen = true;
        let frozen = app
            .oneshot(req(
                "POST",
                "/review/comments",
                Some(json!({
                    "anchor": { "kind": "file", "path": "src/code.rs" },
                    "severity": "Nit",
                    "body": "ok",
                    "snapshot_id": 1
                })),
            ))
            .await
            .unwrap();
        assert_eq!(frozen.status(), StatusCode::CONFLICT);
        assert_eq!(response_json(frozen).await["error"], "branch_changed");
    }

    #[tokio::test]
    async fn utf8_section_snippet_then_truncates_on_char_boundary_and_rolls_back_on_store_error() {
        let f = Fixture::new("utf8-rollback");
        let long_body = format!("# Intro\n{}\n", "é".repeat(300));
        f.write("docs/utf8.md", long_body.as_bytes());
        let ws = f.snapshot(
            vec!["docs/utf8.md"],
            vec![ChangedFile {
                path: "docs/utf8.md".to_owned(),
                status: FileStatus::Modified,
            }],
            'a',
        );
        let (state, store, _tx) = build_state(ws);
        let app = router(state.clone());

        let created = app
            .clone()
            .oneshot(req(
                "POST",
                "/review/comments",
                Some(json!({
                    "anchor": { "kind": "section", "path": "docs/utf8.md", "heading_path": ["Intro"], "occurrence": 0 },
                    "severity": "Nit",
                    "body": "check length",
                    "snapshot_id": 1
                })),
            ))
            .await
            .unwrap();
        assert_eq!(created.status(), StatusCode::CREATED);
        let json = response_json(created).await;
        assert_eq!(
            json["snippet"].as_str().unwrap().chars().count(),
            MAX_SNIPPET_CHARS
        );

        store.set_fail_save(true);
        let failed = app
            .oneshot(req(
                "POST",
                "/review/comments",
                Some(json!({
                    "anchor": { "kind": "section", "path": "docs/utf8.md", "heading_path": ["Intro"], "occurrence": 0 },
                    "severity": "Blocker",
                    "body": "should rollback",
                    "snapshot_id": 1
                })),
            ))
            .await
            .unwrap();
        assert_eq!(failed.status(), StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(state.record.read().unwrap().comments.len(), 1);
    }

    #[tokio::test]
    async fn concurrent_publish_and_edit_then_preserve_idempotency_lww_and_conflict() {
        let f = Fixture::new("concurrency");
        f.write("lib/app.rs", b"fn run() {}\n");
        let ws = f.snapshot(
            vec!["lib/app.rs"],
            vec![ChangedFile {
                path: "lib/app.rs".to_owned(),
                status: FileStatus::Modified,
            }],
            'a',
        );
        let (state, _store, _tx) = build_state(ws);
        let app = router(state.clone());

        let create_res = app
            .clone()
            .oneshot(req(
                "POST",
                "/review/comments",
                Some(json!({
                    "anchor": { "kind": "file", "path": "lib/app.rs" },
                    "severity": "Blocker",
                    "body": "initial",
                    "snapshot_id": 1
                })),
            ))
            .await
            .unwrap();
        let id = response_json(create_res).await["id"]
            .as_str()
            .unwrap()
            .to_owned();

        let (e1, e2) = tokio::join!(
            app.clone().oneshot(req(
                "PATCH",
                &format!("/review/comments/{id}"),
                Some(json!({ "body": "edit one" })),
            )),
            app.clone().oneshot(req(
                "PATCH",
                &format!("/review/comments/{id}"),
                Some(json!({ "body": "edit two" })),
            ))
        );
        assert_eq!(e1.unwrap().status(), StatusCode::OK);
        assert_eq!(e2.unwrap().status(), StatusCode::OK);
        let body_after = state.record.read().unwrap().comments[0]
            .body
            .as_str()
            .to_owned();
        assert!(body_after == "edit one" || body_after == "edit two");

        let (p1, p2) = tokio::join!(
            app.clone().oneshot(req(
                "POST",
                &format!("/review/comments/{id}/publish"),
                Some(json!({ "snapshot_id": 1 })),
            )),
            app.clone().oneshot(req(
                "POST",
                &format!("/review/comments/{id}/publish"),
                Some(json!({ "snapshot_id": 1 })),
            ))
        );
        assert_eq!(p1.unwrap().status(), StatusCode::OK);
        assert_eq!(p2.unwrap().status(), StatusCode::OK);
        assert_eq!(state.record.read().unwrap().comments.len(), 1);

        let late_edit = app
            .oneshot(req(
                "PATCH",
                &format!("/review/comments/{id}"),
                Some(json!({ "body": "too late" })),
            ))
            .await
            .unwrap();
        assert_eq!(late_edit.status(), StatusCode::CONFLICT);
    }

    #[test]
    fn recompute_orphaned_comments_then_keeps_file_comments_active_on_binary_and_orphans_on_delete()
    {
        let f = Fixture::new("orphan-rules");
        f.write("lib/a.rs", &[0u8, 1, 2]);
        let ws = f.snapshot(
            vec!["lib/a.rs"],
            vec![ChangedFile {
                path: "lib/a.rs".to_owned(),
                status: FileStatus::Modified,
            }],
            'a',
        );
        let snap = build_review_snapshot(SnapshotId::new(1), ws);
        let mut record = ReviewRecord::new(&snap.worktree, snap.branch.clone());
        record.comments.push(ReviewComment {
            id: CommentId::new("01").unwrap(),
            created_at: "2026-12-26T00:00:00Z".into(),
            severity: Severity::Blocker,
            state: CommentState::Published {
                snapshot_sha: CommitSha::new("a".repeat(40)).unwrap(),
            },
            body: CommentBody::new("file note").unwrap(),
            anchor: Anchor::File {
                path: "lib/a.rs".into(),
            },
            anchor_hash: None,
            snippet: None,
            orphaned: false,
        });
        record.comments.push(ReviewComment {
            id: CommentId::new("02").unwrap(),
            created_at: "2026-12-26T00:00:00Z".into(),
            severity: Severity::Question,
            state: CommentState::Published {
                snapshot_sha: CommitSha::new("a".repeat(40)).unwrap(),
            },
            body: CommentBody::new("line note").unwrap(),
            anchor: Anchor::Lines {
                path: "lib/a.rs".into(),
                range: LineRange::new(1, 1).unwrap(),
            },
            anchor_hash: Some(hash_sha256_hex("fn x() {}")),
            snippet: Some("fn x() {}".into()),
            orphaned: false,
        });

        assert!(recompute_orphaned_comments_for_snapshot(&mut record, &snap));
        assert!(!record.comments[0].orphaned);
        assert!(record.comments[1].orphaned);

        let deleted_ws = f.snapshot(
            vec!["lib/a.rs"],
            vec![ChangedFile {
                path: "lib/a.rs".to_owned(),
                status: FileStatus::Deleted,
            }],
            'b',
        );
        let deleted_snap = build_review_snapshot(SnapshotId::new(2), deleted_ws);
        assert!(recompute_orphaned_comments_for_snapshot(
            &mut record,
            &deleted_snap
        ));
        assert!(record.comments[0].orphaned);
        assert!(record.comments[1].orphaned);
    }

    #[tokio::test]
    async fn publish_all_then_transitions_only_drafts_and_preserves_existing_published_sha() {
        let f = Fixture::new("publish-all");
        f.write("lib/a.rs", b"fn a() {}\n");
        let ws1 = f.snapshot(
            vec!["lib/a.rs"],
            vec![ChangedFile {
                path: "lib/a.rs".to_owned(),
                status: FileStatus::Modified,
            }],
            'a',
        );
        let (state, _store, _tx) = build_state(ws1);
        let app = router(state.clone());

        let c1 = response_json(
            app.clone()
                .oneshot(req(
                    "POST",
                    "/review/comments",
                    Some(json!({
                        "anchor": { "kind": "file", "path": "lib/a.rs" },
                        "severity": "Blocker",
                        "body": "first",
                        "snapshot_id": 1
                    })),
                ))
                .await
                .unwrap(),
        )
        .await;
        let c1_id = c1["id"].as_str().unwrap().to_owned();
        app.clone()
            .oneshot(req(
                "POST",
                &format!("/review/comments/{c1_id}/publish"),
                Some(json!({ "snapshot_id": 1 })),
            ))
            .await
            .unwrap();

        let c2 = response_json(
            app.clone()
                .oneshot(req(
                    "POST",
                    "/review/comments",
                    Some(json!({
                        "anchor": { "kind": "lines", "path": "lib/a.rs", "start_line": 1, "end_line": 1 },
                        "severity": "Nit",
                        "body": "second",
                        "snapshot_id": 1
                    })),
                ))
                .await
                .unwrap(),
        )
        .await;
        let c2_id = c2["id"].as_str().unwrap().to_owned();

        let ws2 = f.snapshot(
            vec!["lib/a.rs"],
            vec![ChangedFile {
                path: "lib/a.rs".to_owned(),
                status: FileStatus::Modified,
            }],
            'b',
        );
        state
            .snapshots
            .write()
            .unwrap()
            .insert(build_review_snapshot(SnapshotId::new(2), ws2));

        let res = app
            .oneshot(req(
                "POST",
                "/review/comments/publish-all",
                Some(json!({ "snapshot_id": 2 })),
            ))
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let payload = response_json(res).await;
        let published = payload["published"].as_array().unwrap();
        assert_eq!(published.len(), 1);
        assert_eq!(published[0]["id"], c2_id);
        assert_eq!(published[0]["snapshot_sha"], "b".repeat(40));

        let record = state.record.read().unwrap();
        let first = record
            .comments
            .iter()
            .find(|c| c.id.as_str() == c1_id)
            .unwrap();
        assert_eq!(first.snapshot_sha().unwrap().as_str(), "a".repeat(40));
    }

    #[tokio::test]
    async fn comment_created_and_published_on_retained_non_head_snapshot_then_marks_orphaned_against_head(
    ) {
        let f = Fixture::new("non-head-orphan");
        f.write(
            "docs/spec.md",
            b"# One\nFirst body.\n# Two\nOriginal section.\n",
        );
        f.write("lib/unchanged.rs", b"fn original() {}\n");
        let ws1 = f.snapshot(
            vec!["docs/spec.md", "lib/unchanged.rs"],
            vec![
                ChangedFile {
                    path: "docs/spec.md".to_owned(),
                    status: FileStatus::Modified,
                },
                ChangedFile {
                    path: "lib/unchanged.rs".to_owned(),
                    status: FileStatus::Modified,
                },
            ],
            'a',
        );
        let (state, _store, _tx) = build_state(ws1);
        let app = router(state.clone());

        f.write(
            "docs/spec.md",
            b"# One\nFirst body.\n# Two\nModified section.\n# Three\nAdded.\n",
        );
        f.write("lib/unchanged.rs", b"fn rewritten() {}\n");
        let ws2 = f.snapshot(
            vec!["docs/spec.md", "lib/unchanged.rs"],
            vec![ChangedFile {
                path: "docs/spec.md".to_owned(),
                status: FileStatus::Modified,
            }],
            'b',
        );
        state
            .snapshots
            .write()
            .unwrap()
            .insert(build_review_snapshot(SnapshotId::new(2), ws2));

        let create_sec = app
            .clone()
            .oneshot(req(
                "POST",
                "/review/comments",
                Some(json!({
                    "anchor": { "kind": "section", "path": "docs/spec.md", "heading_path": ["Two"], "occurrence": 0 },
                    "severity": "Blocker",
                    "body": "section note",
                    "snapshot_id": 1
                })),
            ))
            .await
            .unwrap();
        assert_eq!(create_sec.status(), StatusCode::CREATED);
        let sec = response_json(create_sec).await;
        let sec_id = sec["id"].as_str().unwrap().to_owned();
        let sec_snippet = sec["snippet"].as_str().unwrap().to_owned();
        assert_eq!(sec["orphaned"], true);
        assert!(sec_snippet.contains("Original section."));

        let create_line = app
            .clone()
            .oneshot(req(
                "POST",
                "/review/comments",
                Some(json!({
                    "anchor": { "kind": "lines", "path": "lib/unchanged.rs", "start_line": 1, "end_line": 1 },
                    "severity": "Question",
                    "body": "line note",
                    "snapshot_id": 1
                })),
            ))
            .await
            .unwrap();
        assert_eq!(create_line.status(), StatusCode::CREATED);
        let line = response_json(create_line).await;
        let line_id = line["id"].as_str().unwrap().to_owned();
        assert_eq!(line["orphaned"], true);
        assert_eq!(line["snippet"], "fn original() {}");

        let section_order = state
            .record
            .read()
            .unwrap()
            .section_orders
            .get("docs/spec.md")
            .cloned()
            .unwrap();
        assert_eq!(section_order.len(), 3);
        assert_eq!(section_order[2].heading_path, vec!["Three".to_owned()]);

        for comment_id in [&sec_id, &line_id] {
            let published = app
                .clone()
                .oneshot(req(
                    "POST",
                    &format!("/review/comments/{comment_id}/publish"),
                    Some(json!({ "snapshot_id": 1 })),
                ))
                .await
                .unwrap();
            assert_eq!(published.status(), StatusCode::OK);
            let body = response_json(published).await;
            assert_eq!(body["snapshot_sha"], "a".repeat(40));
            assert_eq!(body["orphaned"], true);
        }

        let listed = response_json(
            app.clone()
                .oneshot(req("GET", "/review/comments", None))
                .await
                .unwrap(),
        )
        .await;
        let listed_items = listed.as_array().unwrap();
        assert_eq!(listed_items.len(), 2);
        for item in listed_items {
            assert_eq!(item["orphaned"], true);
            assert_eq!(item["snapshot_sha"], "a".repeat(40));
        }
        assert_eq!(listed_items[0]["snippet"], sec_snippet);
        assert_eq!(listed_items[1]["snippet"], "fn original() {}");

        let files = response_json(
            app.clone()
                .oneshot(req("GET", "/review/files", None))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(files["specs_and_docs"][0]["path"], "docs/spec.md");
        assert_eq!(files["specs_and_docs"][0]["orphaned_count"], 1);

        let exported = response_json(
            app.oneshot(req("GET", "/review/export?format=json", None))
                .await
                .unwrap(),
        )
        .await;
        let exported_comments = exported["comments"].as_array().unwrap();
        assert_eq!(exported_comments.len(), 2);
        for item in exported_comments {
            assert_eq!(item["orphaned"], true);
            assert_eq!(item["snapshot_sha"], "a".repeat(40));
        }
        assert_eq!(exported_comments[0]["snippet"], sec_snippet);
        assert_eq!(exported_comments[1]["snippet"], "fn original() {}");
    }

    #[tokio::test]
    async fn publish_with_unknown_snapshot_and_create_on_oversized_file_then_return_409_and_400() {
        let f = Fixture::new("publish-mismatch-and-oversized");
        f.write("lib/a.rs", b"fn a() {}\n");
        f.write(
            "lib/huge.rs",
            &vec![b'a'; containment::MAX_REVIEW_FILE_BYTES as usize + 1],
        );
        let ws = f.snapshot(
            vec!["lib/a.rs", "lib/huge.rs"],
            vec![
                ChangedFile {
                    path: "lib/a.rs".to_owned(),
                    status: FileStatus::Modified,
                },
                ChangedFile {
                    path: "lib/huge.rs".to_owned(),
                    status: FileStatus::Modified,
                },
            ],
            'a',
        );
        let (state, _store, _tx) = build_state(ws);
        let app = router(state);

        let oversized_res = app
            .clone()
            .oneshot(req(
                "POST",
                "/review/comments",
                Some(json!({
                    "anchor": { "kind": "file", "path": "lib/huge.rs" },
                    "severity": "Blocker",
                    "body": "too big",
                    "snapshot_id": 1
                })),
            ))
            .await
            .unwrap();
        assert_eq!(oversized_res.status(), StatusCode::BAD_REQUEST);
        assert_eq!(
            response_json(oversized_res).await["error"],
            "invalid_anchor"
        );

        let created = response_json(
            app.clone()
                .oneshot(req(
                    "POST",
                    "/review/comments",
                    Some(json!({
                        "anchor": { "kind": "file", "path": "lib/a.rs" },
                        "severity": "Nit",
                        "body": "draft",
                        "snapshot_id": 1
                    })),
                ))
                .await
                .unwrap(),
        )
        .await;
        let comment_id = created["id"].as_str().unwrap().to_owned();

        let publish_one = app
            .clone()
            .oneshot(req(
                "POST",
                &format!("/review/comments/{comment_id}/publish"),
                Some(json!({ "snapshot_id": 99 })),
            ))
            .await
            .unwrap();
        assert_eq!(publish_one.status(), StatusCode::CONFLICT);
        assert_eq!(
            response_json(publish_one).await["error"],
            "snapshot_mismatch"
        );

        let publish_all = app
            .oneshot(req(
                "POST",
                "/review/comments/publish-all",
                Some(json!({ "snapshot_id": 99 })),
            ))
            .await
            .unwrap();
        assert_eq!(publish_all.status(), StatusCode::CONFLICT);
        assert_eq!(
            response_json(publish_all).await["error"],
            "snapshot_mismatch"
        );
    }
}
