use std::{collections::HashSet, sync::Arc};

use axum::{
    extract::{OriginalUri, Path as AxumPath, State},
    http::{header, HeaderValue, StatusCode, Uri},
    response::{Html, IntoResponse, Response},
    Json,
};
use percent_encoding::percent_decode_str;
use serde::Serialize;

use super::{
    containment,
    page::{self, PreloadedView, RenderedFileView},
    sections::{
        compute_section_counts, evaluate_section_statuses, EvaluatedSection, SectionCounts,
    },
    snapshot::{load_cached_file_entry, CachedFileEntry},
    state::ReviewAppState,
    types::{BranchKey, FileStatus, SnapshotId, WorktreeRoot},
};
use crate::{source_link::has_valid_percent_encoding, viewer::request_diagram};

#[derive(Clone, Debug, Serialize)]
pub(super) struct FileViewResponse {
    path: String,
    kind: &'static str,
    status: Option<&'static str>,
    old_path: Option<String>,
    snapshot_id: u64,
    head_sha: String,
    line_count: Option<usize>,
    byte_size: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    sections: Option<Vec<EvaluatedSection>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    section_counts: Option<SectionCounts>,
    html: String,
}

#[derive(Clone, Debug, Serialize)]
pub(super) struct ErrorResponse {
    error: &'static str,
    message: String,
}

pub(super) struct ViewSnapshotMeta {
    pub(super) id: SnapshotId,
    pub(super) is_head: bool,
    pub(super) branch: BranchKey,
    pub(super) base: String,
    pub(super) head_sha: String,
    pub(super) short_head: String,
    pub(super) worktree: WorktreeRoot,
    pub(super) tracked_paths: HashSet<String>,
    pub(super) visible_untracked_paths: HashSet<String>,
    pub(super) deleted_paths: HashSet<String>,
    pub(super) deleted: bool,
    pub(super) file_status: Option<FileStatus>,
    pub(super) cached_entry: Option<CachedFileEntry>,
}

pub(super) enum SnapshotLookup {
    Found(Box<ViewSnapshotMeta>),
    Missing(String),
}

pub(super) enum ResolveEntryError {
    NotFound,
    SnapshotMismatch(String),
}

pub(super) fn query_param<'a>(uri: &'a Uri, name: &str) -> Option<&'a str> {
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

pub(super) fn normalize_view_path(uri: &Uri) -> Option<String> {
    let raw = uri.path().strip_prefix("/review/view/")?;
    if !has_valid_percent_encoding(raw) {
        return None;
    }
    let decoded = percent_decode_str(raw).decode_utf8().ok()?.into_owned();
    containment::validate_relative_path(&decoded)?;
    Some(decoded)
}

pub(super) fn error_response(status: StatusCode, error: &'static str, message: String) -> Response {
    (status, Json(ErrorResponse { error, message })).into_response()
}

pub(super) fn conflict_response(error: &'static str, message: String) -> Response {
    error_response(StatusCode::CONFLICT, error, message)
}

pub(super) fn snapshot_conflict_response(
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

pub(super) fn status_fields(status: &FileStatus) -> (&'static str, Option<String>) {
    match status {
        FileStatus::Added => ("added", None),
        FileStatus::Modified => ("modified", None),
        FileStatus::Deleted => ("deleted", None),
        FileStatus::Renamed { old_path } => ("renamed", Some(old_path.clone())),
    }
}

pub(super) fn lookup_snapshot_for_view(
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
        base: snapshot.base.clone(),
        head_sha: snapshot.head_sha.as_str().to_owned(),
        short_head: snapshot.head_sha.short().to_owned(),
        worktree: snapshot.worktree.clone(),
        tracked_paths: snapshot.tracked_paths.clone(),
        visible_untracked_paths: snapshot.visible_untracked_paths.clone(),
        deleted_paths: snapshot.deleted_paths.clone(),
        deleted,
        file_status,
        cached_entry,
    }))
}

pub(super) async fn resolve_entry_for_view(
    state: &ReviewAppState,
    meta: &ViewSnapshotMeta,
    relative_path: &str,
) -> Result<CachedFileEntry, ResolveEntryError> {
    if let Some(entry) = &meta.cached_entry {
        return Ok(entry.clone());
    }
    if !containment::is_path_allowed(
        relative_path,
        &meta.tracked_paths,
        &meta.visible_untracked_paths,
    ) {
        return Err(ResolveEntryError::NotFound);
    }
    if !meta.is_head {
        return Err(ResolveEntryError::SnapshotMismatch(format!(
            "Unchanged file '{relative_path}' is not cached in snapshot {}.",
            meta.id.get()
        )));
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
        return Err(ResolveEntryError::NotFound);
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

async fn render_cached_entry(
    state: &ReviewAppState,
    meta: &ViewSnapshotMeta,
    relative_path: &str,
    entry: CachedFileEntry,
) -> Result<
    (
        RenderedFileView,
        Option<Vec<EvaluatedSection>>,
        Option<SectionCounts>,
    ),
    String,
> {
    match entry {
        CachedFileEntry::Deleted => Ok((page::deleted_notice_view(), None, None)),
        CachedFileEntry::Oversized {
            byte_size,
            max_allowed,
            revision,
        } => Ok((
            page::oversized_notice_view(byte_size, max_allowed, revision),
            None,
            None,
        )),
        CachedFileEntry::Binary { revision } => {
            Ok((page::binary_notice_view(revision), None, None))
        }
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
            let session_token = state.session_token.clone();
            let snapshot_id = meta.id.get();
            let path_owned = relative_path.to_owned();
            let tracked = meta.tracked_paths.clone();
            let untracked = meta.visible_untracked_paths.clone();
            let deleted = meta.deleted_paths.clone();
            let eval_for_render = evaluated.clone();
            let (rendered, diagrams) = tokio::task::spawn_blocking(move || {
                page::render_text_view(
                    &session_token,
                    snapshot_id,
                    &path_owned,
                    &content,
                    byte_size,
                    revision,
                    eval_for_render.as_deref().unwrap_or(&[]),
                    |candidate| {
                        containment::is_path_allowed(candidate, &tracked, &untracked)
                            || deleted.contains(candidate)
                    },
                )
            })
            .await
            .map_err(|err| err.to_string())?;
            if !diagrams.is_empty() {
                let mut cache = state
                    .snapshots
                    .write()
                    .expect("snapshot cache lock should not poison");
                for (key, diagram) in diagrams {
                    cache.store_diagram_for_branch(meta.id, &meta.branch, key, diagram);
                }
            }
            Ok((rendered, evaluated, section_counts))
        }
    }
}

pub(super) async fn file_view(
    State(state): State<Arc<ReviewAppState>>,
    OriginalUri(uri): OriginalUri,
) -> Response {
    let wants_json = query_param(&uri, "format") == Some("json");
    let raw_snapshot_id = query_param(&uri, "snapshot_id");
    let Some(relative_path) = normalize_view_path(&uri) else {
        return view_not_found(&state, wants_json);
    };

    let meta = match lookup_snapshot_for_view(&state, raw_snapshot_id, &relative_path) {
        SnapshotLookup::Found(meta) => meta,
        SnapshotLookup::Missing(message) => {
            return snapshot_conflict_response(&state, wants_json, message);
        }
    };

    let (rendered, sections, section_counts) = if meta.deleted {
        (page::deleted_notice_view(), None, None)
    } else {
        let entry = match resolve_entry_for_view(&state, &meta, &relative_path).await {
            Ok(entry) => entry,
            Err(ResolveEntryError::NotFound) => {
                return view_not_found(&state, wants_json);
            }
            Err(ResolveEntryError::SnapshotMismatch(message)) => {
                return snapshot_conflict_response(&state, wants_json, message);
            }
        };
        match render_cached_entry(&state, &meta, &relative_path, entry).await {
            Ok(result) => result,
            Err(err) => {
                return error_response(StatusCode::INTERNAL_SERVER_ERROR, "render_error", err);
            }
        }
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
            head_sha: meta.head_sha,
            line_count: rendered.line_count,
            byte_size: rendered.byte_size,
            sections,
            section_counts,
            html: rendered.html,
        })
        .into_response();
    }

    let shell = state.owned_shell_context_from_fields(
        meta.base,
        &meta.branch,
        meta.head_sha,
        meta.short_head,
        meta.id,
    );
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

pub(super) fn view_not_found(state: &ReviewAppState, wants_json: bool) -> Response {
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

pub(super) async fn diagram(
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
            format!(
                "Requested snapshot_id '{snapshot_id}' is unavailable for branch '{active_branch}'."
            ),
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
