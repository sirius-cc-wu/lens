use std::path::Path;

use axum::{
    http::StatusCode,
    response::{Html, IntoResponse, Response},
};
use sha2::{Digest, Sha256};

use super::routes::ReviewAppState;
use crate::{
    markdown::{escape_html, render_review_markdown, render_review_standalone_plantuml},
    target::{document_kind, DocumentKind},
    viewer::{
        format_byte_size, format_oversized_notice_message, inject_capability,
        render_source_table_rows,
    },
};

pub(super) struct RenderedFileView {
    pub(super) kind: &'static str,
    pub(super) line_count: Option<usize>,
    pub(super) byte_size: Option<u64>,
    pub(super) revision: Option<String>,
    pub(super) html: String,
}

pub(super) struct PreloadedView<'a> {
    pub(super) path: &'a str,
    pub(super) status: Option<&'static str>,
    pub(super) old_path: Option<&'a str>,
    pub(super) rendered: &'a RenderedFileView,
}

pub(super) fn diagram_key(path: &str, index: usize) -> String {
    let mut hasher = Sha256::new();
    hasher.update(path.as_bytes());
    hasher.update([0u8]);
    hasher.update(index.to_string().as_bytes());
    format!("{:x}", hasher.finalize())[..16].to_owned()
}

pub(super) fn render_text_view(
    state: &ReviewAppState,
    path: &str,
    content: &str,
    byte_size: u64,
    revision: String,
) -> RenderedFileView {
    let diagram_prefix = format!("/review/diagrams/{}", state.snapshot_id.get());
    let line_count = content.lines().count();
    match document_kind(Path::new(path)) {
        Some(DocumentKind::Markdown) => {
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
            RenderedFileView {
                kind: "markdown",
                line_count: Some(line_count),
                byte_size: Some(byte_size),
                revision: Some(revision),
                html: inject_capability(&rendered.html, &state.session_token),
            }
        }
        Some(DocumentKind::PlantUml) => {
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
            RenderedFileView {
                kind: "plantuml",
                line_count: Some(line_count),
                byte_size: Some(byte_size),
                revision: Some(revision),
                html,
            }
        }
        None => RenderedFileView {
            kind: "source",
            line_count: Some(line_count),
            byte_size: Some(byte_size),
            revision: Some(revision),
            html: render_source_table(content),
        },
    }
}

pub(super) fn deleted_notice_view() -> RenderedFileView {
    render_notice_view(
        "deleted",
        "File deleted",
        "This changed file was deleted in the current working tree.",
        None,
    )
}

pub(super) fn oversized_notice_view(
    byte_size: u64,
    max_allowed: u64,
    revision: String,
) -> RenderedFileView {
    let message = format_oversized_notice_message(byte_size, max_allowed);
    render_notice_view(
        "oversized",
        "File too large to display",
        &message,
        Some(revision),
    )
}

pub(super) fn binary_notice_view(revision: String) -> RenderedFileView {
    render_notice_view(
        "binary",
        "Binary file",
        "Binary file cannot be displayed as text.",
        Some(revision),
    )
}

pub(super) fn render_notice_view(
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
    render_source_table_rows(content, &mut rows);
    format!(
        r#"<div class="source-content"><table class="source-table"><tbody>{rows}</tbody></table></div>"#
    )
}

pub(super) fn render_workbench_shell(
    state: &ReviewAppState,
    preloaded: Option<PreloadedView<'_>>,
) -> String {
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

pub(super) fn not_found_html(state: &ReviewAppState) -> Response {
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

pub(super) fn conflict_html(state: &ReviewAppState, message: &str) -> Response {
    let rendered = render_notice_view("snapshot_mismatch", "Snapshot mismatch", message, None);
    (
        StatusCode::CONFLICT,
        Html(render_workbench_shell(
            state,
            Some(PreloadedView {
                path: "Snapshot mismatch",
                status: None,
                old_path: None,
                rendered: &rendered,
            }),
        )),
    )
        .into_response()
}
