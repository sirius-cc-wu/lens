use std::path::Path;

use axum::{
    http::StatusCode,
    response::{Html, IntoResponse, Response},
};
use sha2::{Digest, Sha256};

use super::{
    diff::BaseComparison,
    sections::{
        render_review_markdown_with_sections, EvaluatedSection, ReviewMarkdownRender,
        SectionCounts, SectionWrapper,
    },
};
use crate::{
    markdown::{escape_html, render_standalone_plantuml_with_url, Diagram},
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
    pub(super) section_counts: Option<SectionCounts>,
    pub(super) base_comparison: Option<&'a BaseComparison>,
}

pub(super) struct ShellContext<'a> {
    pub(super) session_token: &'a str,
    pub(super) base: &'a str,
    pub(super) branch: &'a str,
    pub(super) head_sha: &'a str,
    pub(super) short_head: &'a str,
    pub(super) snapshot_id: u64,
    pub(super) branch_frozen: bool,
    pub(super) pending_branch: Option<&'a str>,
}

pub(super) struct TextViewInput<'a> {
    pub(super) session_token: &'a str,
    pub(super) snapshot_id: u64,
    pub(super) path: &'a str,
    pub(super) content: &'a str,
    pub(super) byte_size: u64,
    pub(super) revision: String,
    pub(super) evaluated_sections: &'a [EvaluatedSection],
}

struct ShellBodyParts {
    title: String,
    active_attrs: String,
    header_html: String,
    body_html: String,
}

pub(super) fn diagram_key(path: &str, index: usize) -> String {
    let mut hasher = Sha256::new();
    hasher.update(path.as_bytes());
    hasher.update([0u8]);
    hasher.update(index.to_string().as_bytes());
    format!("{:x}", hasher.finalize())[..16].to_owned()
}

pub(super) fn render_text_view(
    input: TextViewInput<'_>,
    is_authorized_link: impl Fn(&str) -> bool,
) -> (RenderedFileView, Vec<(String, Diagram)>) {
    let diagram_prefix = format!("/review/diagrams/{}", input.snapshot_id);
    let line_count = input.content.lines().count();
    match document_kind(Path::new(input.path)) {
        Some(DocumentKind::Markdown) => {
            let (preamble_eval, heading_evals) = match input.evaluated_sections.first() {
                Some(first) if first.level == 0 => (Some(first), &input.evaluated_sections[1..]),
                _ => (None, input.evaluated_sections),
            };
            let preamble = preamble_eval.map(|sec| SectionWrapper {
                key_id: &sec.key_id,
                state: sec.status.as_str(),
                level: sec.level,
            });
            let headings: Vec<SectionWrapper<'_>> = heading_evals
                .iter()
                .map(|sec| SectionWrapper {
                    key_id: &sec.key_id,
                    state: sec.status.as_str(),
                    level: sec.level,
                })
                .collect();
            let rendered = render_review_markdown_with_sections(
                ReviewMarkdownRender {
                    markdown: input.content,
                    current_path: input.path,
                    snapshot_id: input.snapshot_id,
                    diagram_url_prefix: &diagram_prefix,
                    preamble,
                    headings: &headings,
                },
                |idx| diagram_key(input.path, idx),
                is_authorized_link,
            );
            let diagrams: Vec<(String, Diagram)> = rendered
                .diagrams
                .into_iter()
                .enumerate()
                .map(|(idx, diagram)| (diagram_key(input.path, idx), diagram))
                .collect();
            (
                RenderedFileView {
                    kind: "markdown",
                    line_count: Some(line_count),
                    byte_size: Some(input.byte_size),
                    revision: Some(input.revision),
                    html: inject_capability(&rendered.html, input.session_token),
                },
                diagrams,
            )
        }
        Some(DocumentKind::PlantUml) => {
            let key = diagram_key(input.path, 0);
            let rendered =
                render_standalone_plantuml_with_url(&diagram_prefix, &key, input.content);
            let diagrams: Vec<(String, Diagram)> = rendered
                .diagrams
                .into_iter()
                .map(|diagram| (key.clone(), diagram))
                .collect();
            let visual_html = inject_capability(&rendered.html, input.session_token);
            let source_html = render_source_table(input.content);
            let html = format!(
                r#"<div class="puml-view" data-puml-view><div class="puml-toggle" role="tablist" aria-label="PlantUML view mode"><button type="button" class="puml-tab is-active" data-puml-tab="visual" role="tab" aria-selected="true">Diagram</button><button type="button" class="puml-tab" data-puml-tab="source" role="tab" aria-selected="false">Source</button></div><div class="puml-panel" data-puml-panel="visual">{visual_html}</div><div class="puml-panel" data-puml-panel="source" hidden>{source_html}</div></div>"#
            );
            (
                RenderedFileView {
                    kind: "plantuml",
                    line_count: Some(line_count),
                    byte_size: Some(input.byte_size),
                    revision: Some(input.revision),
                    html,
                },
                diagrams,
            )
        }
        None => (
            RenderedFileView {
                kind: "source",
                line_count: Some(line_count),
                byte_size: Some(input.byte_size),
                revision: Some(input.revision),
                html: render_source_table(input.content),
            },
            Vec::new(),
        ),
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
    render_source_table_rows(content, &mut rows);
    format!(
        r#"<div class="source-content"><table class="source-table"><tbody>{rows}</tbody></table></div>"#
    )
}

fn render_file_toggle_button(section_counts: Option<SectionCounts>, branch_frozen: bool) -> String {
    let total = section_counts.map_or(0, |counts| counts.total);
    let all_reviewed =
        total > 0 && section_counts.is_some_and(|counts| counts.reviewed == counts.total);
    let label = if all_reviewed {
        "Mark File Unreviewed"
    } else {
        "Mark File Reviewed"
    };
    let aria_pressed = if all_reviewed { "true" } else { "false" };
    let disabled_attr = if branch_frozen || total == 0 {
        " disabled"
    } else {
        ""
    };
    format!(
        r#"<button type="button" class="review-mark-file-btn" data-mark-file-reviewed aria-pressed="{aria_pressed}"{disabled_attr}>{label}</button>"#
    )
}

const MOBILE_DRAWER_TOGGLE_HTML: &str = r#"<button type="button" class="review-mobile-drawer-toggle" data-mobile-drawer-toggle="1" aria-expanded="false" aria-controls="review-sidebar">Files</button>"#;

fn build_shell_body_parts(
    escaped_base: &str,
    branch_frozen: bool,
    preloaded: Option<PreloadedView<'_>>,
) -> ShellBodyParts {
    let Some(view) = preloaded else {
        return ShellBodyParts {
            title: format!("Lens Review: {escaped_base}"),
            active_attrs: String::new(),
            header_html: format!(
                r#"<div class="review-file-heading">{MOBILE_DRAWER_TOGGLE_HTML}<h1 id="review-file-title">Select a file to review</h1></div><div class="review-file-actions" id="review-file-meta-wrap"></div>"#
            ),
            body_html: format!(
                r#"<div class="review-empty">Select a changed file from the sidebar to inspect it relative to <code>{escaped_base}</code>.</div>"#
            ),
        };
    };
    let escaped_path = escape_html(view.path);
    let status_html = render_status_badge(view.status, view.old_path);
    let meta_html = match (view.rendered.line_count, view.rendered.byte_size) {
        (Some(lines), Some(bytes)) => format!(
            r#"<span class="review-file-meta">{lines} lines • {}</span>"#,
            format_byte_size(bytes)
        ),
        _ => String::new(),
    };
    let status_attr = view
        .status
        .map(|status| format!(r#" data-active-status="{}""#, escape_html(status)))
        .unwrap_or_default();
    let revision_attr = view
        .rendered
        .revision
        .as_deref()
        .map(|rev| format!(r#" data-active-revision="{}""#, escape_html(rev)))
        .unwrap_or_default();
    let active_attrs = format!(
        r#" data-active-path="{escaped_path}" data-active-kind="{}"{status_attr}{revision_attr}"#,
        view.rendered.kind
    );
    let mark_file_btn = if view.rendered.kind == "markdown" {
        render_file_toggle_button(view.section_counts, branch_frozen)
    } else {
        String::new()
    };
    let header_html = format!(
        r#"<div class="review-file-heading">{MOBILE_DRAWER_TOGGLE_HTML}<h1 id="review-file-title">{escaped_path}</h1>{status_html}</div><div class="review-file-actions" id="review-file-meta-wrap">{meta_html}{mark_file_btn}</div>"#
    );
    ShellBodyParts {
        title: format!("Lens Review: {escaped_path}"),
        active_attrs,
        header_html,
        body_html: view.rendered.html.clone(),
    }
}

fn escape_json_for_script_tag(json: &str) -> String {
    json.replace('<', r"\u003c").replace('>', r"\u003e")
}

pub(super) fn render_workbench_shell(
    context: &ShellContext<'_>,
    preloaded: Option<PreloadedView<'_>>,
) -> String {
    let token = context.session_token;
    let escaped_base = escape_html(context.base);
    let escaped_branch = escape_html(context.branch);
    let escaped_head = escape_html(context.head_sha);
    let escaped_short_head = escape_html(context.short_head);
    let snapshot_id = context.snapshot_id;
    let frozen_attr = if context.branch_frozen {
        "true"
    } else {
        "false"
    };
    let pending_branch_attr = context
        .pending_branch
        .map(|branch| format!(r#" data-pending-branch="{}""#, escape_html(branch)))
        .unwrap_or_default();
    let base_comparison_json = preloaded
        .as_ref()
        .and_then(|view| view.base_comparison)
        .and_then(|cmp| serde_json::to_string(cmp).ok())
        .map(|json| escape_json_for_script_tag(&json))
        .unwrap_or_else(|| "null".to_owned());
    let ShellBodyParts {
        title,
        active_attrs,
        header_html,
        body_html,
    } = build_shell_body_parts(&escaped_base, context.branch_frozen, preloaded);

    format!(
        r#"<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <meta name="referrer" content="no-referrer">
  <link rel="icon" href="data:,">
  <title>{title}</title>
  <link rel="stylesheet" href="/katex.css?token={token}">
  <link rel="stylesheet" href="/document-content.css?token={token}">
  <link rel="stylesheet" href="/review.css?token={token}">
</head>
<body>
  <div class="review-shell" data-session-token="{token}" data-snapshot-id="{snapshot_id}" data-base="{escaped_base}" data-branch="{escaped_branch}" data-head-sha="{escaped_head}" data-branch-frozen="{frozen_attr}"{pending_branch_attr}{active_attrs}>
    <div id="review-drawer-backdrop" class="review-drawer-backdrop" hidden></div>
    <aside id="review-sidebar" class="review-sidebar" aria-label="Changed files">
      <header class="review-sidebar-header">
        <div class="review-sidebar-title-row">
          <p class="eyebrow">Lens Review</p>
          <button type="button" class="review-drawer-close" data-mobile-drawer-close="1" aria-label="Close files drawer">Close</button>
        </div>
        <p class="review-context-meta">
          <span class="review-branch" id="review-branch">{escaped_branch}</span>
          <span class="review-base">vs <code id="review-base">{escaped_base}</code></span>
          <code class="review-head" id="review-head">{escaped_short_head}</code>
        </p>
      </header>
      <nav id="review-sidebar-list" class="review-sidebar-list" aria-label="Changed files list"></nav>
    </aside>
    <main class="review-main">
      <div class="review-sticky-top" id="review-sticky-top">
        <div id="review-banners" class="review-banners"></div>
        <header class="review-file-header" id="review-file-header">{header_html}</header>
      </div>
      <article id="review-document" class="review-document">{body_html}</article>
    </main>
  </div>
  <script type="application/json" id="review-base-comparison">{base_comparison_json}</script>
  <script src="/katex.js?token={token}"></script>
  <script src="/mermaid.js?token={token}"></script>
  <script src="/viewer-media.js?token={token}"></script>
  <script src="/review-preservation.js?token={token}"></script>
  <script src="/review-sse.js?token={token}"></script>
  <script src="/review-export-modal.js?token={token}"></script>
  <script src="/review-comments.js?token={token}"></script>
  <script src="/review-ui.js?token={token}"></script>
  <script src="/review-diff.js?token={token}"></script>
  <script src="/review-lightbox.js?token={token}"></script>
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

pub(super) fn not_found_html(context: &ShellContext<'_>) -> Response {
    let rendered = render_notice_view(
        "not_found",
        "File unavailable",
        "The requested file is not available in this review session.",
        None,
    );
    (
        StatusCode::NOT_FOUND,
        Html(render_workbench_shell(
            context,
            Some(PreloadedView {
                path: "Unavailable",
                status: None,
                old_path: None,
                rendered: &rendered,
                section_counts: None,
                base_comparison: None,
            }),
        )),
    )
        .into_response()
}

pub(super) fn conflict_html(context: &ShellContext<'_>, message: &str) -> Response {
    let rendered = render_notice_view("snapshot_mismatch", "Snapshot mismatch", message, None);
    (
        StatusCode::CONFLICT,
        Html(render_workbench_shell(
            context,
            Some(PreloadedView {
                path: "Snapshot mismatch",
                status: None,
                old_path: None,
                rendered: &rendered,
                section_counts: None,
                base_comparison: None,
            }),
        )),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn render_standalone_plantuml_with_url_then_uses_review_diagram_prefix_and_key() {
        let source = "@startuml\nAlice -> Bob\n@enduml";

        let document =
            render_standalone_plantuml_with_url("/review/diagrams/12/", "abc123", source);

        assert_eq!(document.diagrams.len(), 1);
        assert_eq!(document.diagrams[0].source, source);
        assert!(document
            .html
            .contains(r#"src="/review/diagrams/12/abc123""#));
    }
}
