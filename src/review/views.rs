use std::sync::Arc;

use axum::{
    extract::{OriginalUri, Path as AxumPath, State},
    http::{header, HeaderValue, StatusCode, Uri},
    response::{Html, IntoResponse, Response},
    Json,
};
use percent_encoding::percent_decode_str;
use serde::Serialize;

use super::{
    containment::{self, MAX_REVIEW_FILE_BYTES},
    diff::{
        compare_markdown_with_base, compare_source_with_base, unavailable_base_comparison,
        unchanged_markdown_comparison, unchanged_source_comparison, BaseComparison,
        BaseUnavailableWireReason,
    },
    page::{self, PreloadedView, RenderedFileView, TextViewInput},
    sections::{
        compute_section_counts, evaluate_section_statuses, EvaluatedSection, SectionCounts,
    },
    snapshot::{load_cached_file_entry, CachedFileEntry, ReviewSnapshot},
    state::{DiagramLookup, ReviewAppState},
    types::{FileStatus, SnapshotId},
    BaseObject,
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
    #[serde(skip_serializing_if = "Option::is_none")]
    base_comparison: Option<BaseComparison>,
    html: String,
}

#[derive(Clone, Debug, Serialize)]
pub(super) struct ErrorResponse {
    error: &'static str,
    message: String,
}

pub(super) struct ResolvedViewSnapshot {
    pub(super) snapshot: Arc<ReviewSnapshot>,
    pub(super) is_head: bool,
    pub(super) deleted: bool,
    pub(super) file_status: Option<FileStatus>,
    pub(super) cached_entry: Option<CachedFileEntry>,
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

pub(super) fn parse_snapshot_id_param(
    state: &ReviewAppState,
    raw_snapshot_id: Option<&str>,
) -> Result<Option<SnapshotId>, String> {
    let Some(raw) = raw_snapshot_id else {
        return Ok(None);
    };
    raw.parse::<u64>()
        .map(|v| Some(SnapshotId::new(v)))
        .map_err(|_| {
            let head = state.head_snapshot();
            format!(
                "Requested snapshot_id '{raw}' does not match active snapshot {}.",
                head.id.get()
            )
        })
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

pub(super) fn resolve_view_snapshot(
    state: &ReviewAppState,
    requested: Option<SnapshotId>,
    relative_path: &str,
) -> Result<ResolvedViewSnapshot, String> {
    let (snapshot, is_head, cached_entry) = state
        .resolve_snapshot_with_entry(requested, relative_path)
        .map_err(|mismatch| mismatch.message)?;
    let deleted = snapshot.deleted_paths.contains(relative_path);
    let file_status = snapshot.changed_lookup.get(relative_path).cloned();
    Ok(ResolvedViewSnapshot {
        snapshot,
        is_head,
        deleted,
        file_status,
        cached_entry,
    })
}

pub(super) async fn resolve_entry_for_view(
    state: &ReviewAppState,
    resolved: &ResolvedViewSnapshot,
    relative_path: &str,
) -> Result<CachedFileEntry, ResolveEntryError> {
    if let Some(entry) = &resolved.cached_entry {
        return Ok(entry.clone());
    }
    if !resolved.snapshot.contained_scope().allows(relative_path) {
        return Err(ResolveEntryError::NotFound);
    }
    if !resolved.is_head {
        return Err(ResolveEntryError::SnapshotMismatch(format!(
            "Unchanged file '{relative_path}' is not cached in snapshot {}.",
            resolved.snapshot.id.get()
        )));
    }
    let snap = resolved.snapshot.clone();
    let path_owned = relative_path.to_owned();
    let loaded = tokio::task::spawn_blocking(move || {
        load_cached_file_entry(snap.contained_scope(), &path_owned)
    })
    .await
    .ok()
    .flatten();
    let Some(entry) = loaded else {
        return Err(ResolveEntryError::NotFound);
    };
    state.cache_viewed_file_if_current(
        resolved.snapshot.id,
        &resolved.snapshot.branch,
        relative_path.to_owned(),
        entry.clone(),
    );
    Ok(entry)
}

enum PendingBaseInput {
    Cached(BaseComparison),
    Unchanged,
    Read(BaseObject),
    FreshUnavailable(BaseComparison),
}

async fn resolve_base_input(
    state: &ReviewAppState,
    snapshot: &Arc<ReviewSnapshot>,
    relative_path: &str,
    file_status: Option<&FileStatus>,
) -> PendingBaseInput {
    if let Some(cached) = state.base_comparison(snapshot.id, &snapshot.branch, relative_path) {
        return PendingBaseInput::Cached(cached);
    }
    let Some(status) = file_status else {
        return PendingBaseInput::Unchanged;
    };
    let base_path = match status {
        FileStatus::Renamed { old_path } => old_path.as_str(),
        _ => relative_path,
    };
    match state
        .git
        .read_base_text(
            &snapshot.worktree,
            &snapshot.merge_base,
            base_path,
            MAX_REVIEW_FILE_BYTES as usize,
        )
        .await
    {
        Ok(base_object) => PendingBaseInput::Read(base_object),
        Err(err) => {
            eprintln!("Base diff unavailable for '{relative_path}': {err}");
            PendingBaseInput::FreshUnavailable(unavailable_base_comparison(
                BaseUnavailableWireReason::GitError,
                "Base diff unavailable",
            ))
        }
    }
}

async fn render_cached_entry(
    state: &ReviewAppState,
    snapshot: &Arc<ReviewSnapshot>,
    relative_path: &str,
    file_status: Option<&FileStatus>,
    entry: CachedFileEntry,
) -> Result<
    (
        RenderedFileView,
        Option<Vec<EvaluatedSection>>,
        Option<SectionCounts>,
        Option<BaseComparison>,
    ),
    String,
> {
    match entry {
        CachedFileEntry::Deleted => Ok((page::deleted_notice_view(), None, None, None)),
        CachedFileEntry::Oversized {
            byte_size,
            max_allowed,
            revision,
        } => Ok((
            page::oversized_notice_view(byte_size, max_allowed, revision),
            None,
            None,
            None,
        )),
        CachedFileEntry::Binary { revision } => {
            Ok((page::binary_notice_view(revision), None, None, None))
        }
        CachedFileEntry::Text {
            content,
            byte_size,
            revision,
            sections,
        } => {
            let base_input = resolve_base_input(state, snapshot, relative_path, file_status).await;
            let needs_store = matches!(
                &base_input,
                PendingBaseInput::Unchanged | PendingBaseInput::Read(_)
            );
            let base_input = Some(base_input);
            let (evaluated, section_counts) = match sections {
                Some(ref list) => {
                    let record = state.record_snapshot();
                    let evaluated =
                        evaluate_section_statuses(list, record.sections.get(relative_path));
                    let counts = compute_section_counts(&evaluated);
                    (Some(evaluated), Some(counts))
                }
                None => (None, None),
            };
            let session_token = state.session_token.clone();
            let snapshot_for_render = snapshot.clone();
            let path_owned = relative_path.to_owned();
            let eval_for_render = evaluated.clone();
            let (rendered, diagrams, base_comparison) = tokio::task::spawn_blocking(move || {
                let computed_base = match (sections.as_deref(), base_input) {
                    (Some(list), Some(PendingBaseInput::Unchanged)) => {
                        Some(unchanged_markdown_comparison(list))
                    }
                    (Some(list), Some(PendingBaseInput::Read(base_obj))) => {
                        Some(compare_markdown_with_base(&content, list, &base_obj))
                    }
                    (None, Some(PendingBaseInput::Unchanged)) => {
                        Some(unchanged_source_comparison())
                    }
                    (None, Some(PendingBaseInput::Read(base_obj))) => {
                        Some(compare_source_with_base(&content, &base_obj))
                    }
                    (
                        _,
                        Some(
                            PendingBaseInput::Cached(cached)
                            | PendingBaseInput::FreshUnavailable(cached),
                        ),
                    ) => Some(cached),
                    _ => None,
                };
                let scope = snapshot_for_render.contained_scope();
                let (rendered, diagrams) = page::render_text_view(
                    TextViewInput {
                        session_token: &session_token,
                        snapshot_id: snapshot_for_render.id.get(),
                        path: &path_owned,
                        content: &content,
                        byte_size,
                        revision,
                        evaluated_sections: eval_for_render.as_deref().unwrap_or(&[]),
                    },
                    |candidate| {
                        scope.allows(candidate)
                            || snapshot_for_render.deleted_paths.contains(candidate)
                    },
                );
                (rendered, diagrams, computed_base)
            })
            .await
            .map_err(|err| err.to_string())?;
            if needs_store {
                if let Some(ref comparison) = base_comparison {
                    state.store_base_comparison(
                        snapshot.id,
                        &snapshot.branch,
                        relative_path.to_owned(),
                        comparison.clone(),
                    );
                }
            }
            state.store_diagrams(snapshot.id, &snapshot.branch, diagrams);
            Ok((rendered, evaluated, section_counts, base_comparison))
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
    let requested_id = match parse_snapshot_id_param(&state, raw_snapshot_id) {
        Ok(id) => id,
        Err(message) => return snapshot_conflict_response(&state, wants_json, message),
    };
    let resolved = match resolve_view_snapshot(&state, requested_id, &relative_path) {
        Ok(resolved) => resolved,
        Err(message) => return snapshot_conflict_response(&state, wants_json, message),
    };

    let (rendered, sections, section_counts, base_comparison) = if resolved.deleted {
        (page::deleted_notice_view(), None, None, None)
    } else {
        let entry = match resolve_entry_for_view(&state, &resolved, &relative_path).await {
            Ok(entry) => entry,
            Err(ResolveEntryError::NotFound) => {
                return view_not_found(&state, wants_json);
            }
            Err(ResolveEntryError::SnapshotMismatch(message)) => {
                return snapshot_conflict_response(&state, wants_json, message);
            }
        };
        match render_cached_entry(
            &state,
            &resolved.snapshot,
            &relative_path,
            resolved.file_status.as_ref(),
            entry,
        )
        .await
        {
            Ok(result) => result,
            Err(err) => {
                return error_response(StatusCode::INTERNAL_SERVER_ERROR, "render_error", err);
            }
        }
    };

    let (status, old_path) = resolved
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
            snapshot_id: resolved.snapshot.id.get(),
            head_sha: resolved.snapshot.head_sha.as_str().to_owned(),
            line_count: rendered.line_count,
            byte_size: rendered.byte_size,
            sections,
            section_counts,
            base_comparison,
            html: rendered.html,
        })
        .into_response();
    }

    let shell = state.owned_shell_context_for(&resolved.snapshot);
    let payload = PreloadedView {
        path: &relative_path,
        status,
        old_path: old_path.as_deref(),
        rendered: &rendered,
        section_counts,
        base_comparison: base_comparison.as_ref(),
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
    let diagram = match state.lookup_diagram(SnapshotId::new(parsed_id), &key) {
        DiagramLookup::Found(diagram) => diagram,
        DiagramLookup::SnapshotUnavailable(active_branch) => {
            return conflict_response(
                "snapshot_mismatch",
                format!(
                    "Requested snapshot_id '{snapshot_id}' is unavailable for branch '{active_branch}'."
                ),
            );
        }
        DiagramLookup::MissingDiagram => {
            return (StatusCode::NOT_FOUND, "Diagram not found").into_response();
        }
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
