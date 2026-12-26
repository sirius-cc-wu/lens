use std::fmt::Write as _;

use super::capability::inject_capability;
use crate::{
    markdown::{escape_html, escape_html_into},
    source_link::AuthorizedSourceFile,
};

const APP_SCRIPT: &str = include_str!("assets/app.js");
const APP_STYLESHEET: &str = include_str!("assets/app.css");
const VIEWER_MEDIA_SCRIPT: &str = include_str!("assets/viewer-media.js");
const DOCUMENT_CONTENT_STYLESHEET: &str = include_str!("assets/document-content.css");
// Bundled Mermaid 11.17.2 from https://cdn.jsdelivr.net/npm/mermaid@11.17.2/dist/mermaid.min.js
const MERMAID_SCRIPT: &str = include_str!("assets/mermaid.min.js");
// Bundled KaTeX 0.16.22 from https://cdn.jsdelivr.net/npm/katex@0.16.22/dist/katex.min.js
const KATEX_SCRIPT: &str = include_str!("assets/katex.min.js");
// Bundled KaTeX 0.16.22 stylesheet with WOFF2 fonts inlined as data URIs
const KATEX_STYLESHEET: &str = include_str!("assets/katex.min.css");

pub(super) fn app_script() -> &'static str {
    embedded_asset(APP_SCRIPT)
}

pub(super) fn app_stylesheet() -> &'static str {
    embedded_asset(APP_STYLESHEET)
}

pub(crate) fn viewer_media_script() -> &'static str {
    embedded_asset(VIEWER_MEDIA_SCRIPT)
}

pub(crate) fn document_content_stylesheet() -> &'static str {
    embedded_asset(DOCUMENT_CONTENT_STYLESHEET)
}

pub(crate) fn mermaid_script() -> &'static str {
    embedded_asset(MERMAID_SCRIPT)
}

pub(crate) fn katex_script() -> &'static str {
    embedded_asset(KATEX_SCRIPT)
}

pub(crate) fn katex_stylesheet() -> &'static str {
    embedded_asset(KATEX_STYLESHEET)
}

pub(crate) fn embedded_asset(asset: &'static str) -> &'static str {
    asset
        .strip_suffix("\r\n")
        .or_else(|| asset.strip_suffix('\n'))
        .unwrap_or(asset)
}

pub(super) fn page(
    title: &str,
    document_html: String,
    document_revision: Option<(&str, u64)>,
    session_token: &str,
) -> String {
    let refresh_attributes = document_revision
        .map(|(document_id, revision)| {
            format!(
                r#" data-document-id="{}" data-document-revision="{revision}""#,
                escape_html(document_id),
            )
        })
        .unwrap_or_default();
    let document_html = inject_capability(&document_html, session_token);
    let escaped_title = escape_html(title);
    format!(
        r#"<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <meta name="referrer" content="no-referrer">
  <link rel="icon" href="data:,">
  <title>Lens: {escaped_title}</title>
  <link rel="stylesheet" href="/katex.css?token={session_token}">
  <link rel="stylesheet" href="/document-content.css?token={session_token}">
  <link rel="stylesheet" href="/app.css?token={session_token}">
</head>
<body>
  <main{refresh_attributes} data-session-token="{session_token}">
    <section class="document-content">
      <header class="document-header"><p class="eyebrow">Lens</p><h1>{escaped_title}</h1></header>
      <article>{document_html}</article>
    </section>
  </main>
  <script src="/katex.js?token={session_token}"></script>
  <script src="/mermaid.js?token={session_token}"></script>
  <script src="/viewer-media.js?token={session_token}"></script>
  <script src="/app.js?token={session_token}"></script>
</body>
</html>"#
    )
}

pub(super) fn document_unavailable_page(session_token: &str) -> String {
    page(
        "Document unavailable",
        format!(
            "<p>Lens can display the selected document, but the requested document is not part of this viewing session.</p><p><a href=\"/?token={session_token}\">Return to the initial document</a></p>"
        ),
        None,
        session_token,
    )
}

pub(super) struct SourceNotice<'a> {
    pub(super) relative_path: &'a str,
    pub(super) heading: &'a str,
    pub(super) message: &'a str,
    pub(super) revision: &'a str,
}

struct SourceShell<'a> {
    main_classes: &'a str,
    relative_path: &'a str,
    revision: &'a str,
    header_meta: &'a str,
    body_html: &'a str,
}

pub(crate) fn render_source_table_rows(content: &str, output: &mut String) {
    for (index, line) in content.lines().enumerate() {
        let line_number = index + 1;
        write!(
            output,
            r##"<tr id="L{line_number}" class="source-line"><td class="line-num"><a href="#L{line_number}">{line_number}</a></td><td class="line-code">"##,
        )
        .expect("writing source line markup to a string cannot fail");
        escape_html_into(line, output);
        output.push_str("</td></tr>");
    }
}

pub(super) fn source_page(file: &AuthorizedSourceFile, session_token: &str) -> String {
    let mut rows = String::with_capacity(file.content.len() + file.line_count * 96);
    render_source_table_rows(&file.content, &mut rows);
    let meta = format!(
        r#"<span class="source-meta">{} lines • {}</span>"#,
        file.line_count,
        format_byte_size(file.byte_size),
    );
    let body = format!(
        r#"<article class="source-content"><table class="source-table"><tbody>{rows}</tbody></table></article>"#
    );
    source_shell(
        SourceShell {
            main_classes: "source-view",
            relative_path: &file.relative_identifier,
            revision: &file.revision,
            header_meta: &meta,
            body_html: &body,
        },
        session_token,
    )
}

pub(super) fn source_notice_page(notice: SourceNotice<'_>, session_token: &str) -> String {
    let body = format!(
        r#"<article class="source-notice-body"><h2>{}</h2><p>{}</p></article>"#,
        escape_html(notice.heading),
        escape_html(notice.message),
    );
    source_shell(
        SourceShell {
            main_classes: "source-view source-notice",
            relative_path: notice.relative_path,
            revision: notice.revision,
            header_meta: "",
            body_html: &body,
        },
        session_token,
    )
}

pub(crate) fn format_oversized_notice_message(byte_size: u64, max_allowed: u64) -> String {
    let formatted_size = format_byte_size(byte_size);
    let formatted_limit = format_byte_size(max_allowed);
    if byte_size > max_allowed && formatted_size == formatted_limit {
        format!(
            "File size ({formatted_size}, {byte_size} B) exceeds maximum supported view limit ({formatted_limit}, {max_allowed} B)."
        )
    } else {
        format!(
            "File size ({formatted_size}) exceeds maximum supported view limit ({formatted_limit})."
        )
    }
}

pub(crate) fn format_byte_size(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

fn source_shell(shell: SourceShell<'_>, session_token: &str) -> String {
    let escaped_path = escape_html(shell.relative_path);
    let escaped_revision = escape_html(shell.revision);
    let main_classes = shell.main_classes;
    let header_meta = shell.header_meta;
    let body_html = shell.body_html;
    format!(
        r#"<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <meta name="referrer" content="no-referrer">
  <link rel="icon" href="data:,">
  <title>Lens: {escaped_path}</title>
  <link rel="stylesheet" href="/document-content.css?token={session_token}">
  <link rel="stylesheet" href="/app.css?token={session_token}">
</head>
<body>
  <main class="{main_classes}" data-source-path="{escaped_path}" data-source-revision="{escaped_revision}" data-session-token="{session_token}">
    <section class="document-content">
      <header class="document-header"><p class="eyebrow"><a href="/?token={session_token}">← Documentation</a></p><div class="source-header-row"><h1>{escaped_path}</h1>{header_meta}</div></header>
      {body_html}
    </section>
  </main>
  <script src="/viewer-media.js?token={session_token}"></script>
  <script src="/app.js?token={session_token}"></script>
</body>
</html>"#
    )
}

pub(crate) fn content_security_policy() -> &'static str {
    "default-src 'self'; base-uri 'none'; font-src 'self' data:; img-src 'self' data:; object-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'"
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::{
        document_unavailable_page, format_oversized_notice_message, katex_stylesheet, page,
        source_notice_page, source_page, SourceNotice,
    };
    use crate::{
        markdown::render,
        source_link::{AuthorizedSourceFile, SourceLinkResolver},
    };

    const TEST_TOKEN: &str = "test-token";

    #[test]
    fn embedded_asset_with_repository_newline_then_omits_only_final_line_ending() {
        // Arrange
        let assets = ["content\n", "content\r\n", "content"];

        // Act
        let bodies = assets.map(super::embedded_asset);

        // Assert
        assert_eq!(bodies, ["content", "content", "content"]);
    }

    #[test]
    fn document_page_then_omits_document_navigation_controls() {
        // Arrange
        let document_content = "<p>Document content</p>";

        // Act
        let document_page = page("README.md", document_content.to_owned(), None, TEST_TOKEN);

        // Assert
        assert!(document_page.contains(document_content));
        assert!(!document_page.contains("Discovered documents"));
        assert!(!document_page.contains("document-catalog"));
        assert!(!document_page.contains("document-search"));
        assert!(!document_page.contains("data-document-navigation-control"));
        assert!(!document_page.contains("data-document-navigation-toggle"));
        assert!(!document_page.contains("<nav id=\"document-navigation\""));
    }

    #[test]
    fn document_page_then_omits_rendering_status_and_disable_control() {
        // Arrange
        let expected_content = "<p>Document content</p>";

        // Act
        let document_page = page("README.md", expected_content.to_owned(), None, TEST_TOKEN);

        // Assert
        assert!(document_page.contains(expected_content));
        assert!(!document_page.contains("PlantUML server rendering"));
        assert!(!document_page.contains("rendering-status"));
        assert!(!document_page.contains("data-disable-renderer"));
    }

    #[test]
    fn document_page_then_includes_session_token_and_no_referrer_policy() {
        // Arrange
        let content = "<p>Content</p>";

        // Act
        let rendered = page("Test", content.to_owned(), None, TEST_TOKEN);

        // Assert
        assert!(rendered.contains(r#"<meta name="referrer" content="no-referrer">"#));
        assert!(rendered.contains(r#"<link rel="icon" href="data:,">"#));
        assert!(rendered.contains(r#"<link rel="stylesheet" href="/katex.css?token=test-token">"#));
        assert!(rendered
            .contains(r#"<link rel="stylesheet" href="/document-content.css?token=test-token">"#));
        assert!(rendered.contains(r#"<link rel="stylesheet" href="/app.css?token=test-token">"#));
        assert!(rendered.contains(r#"<script src="/katex.js?token=test-token"></script>"#));
        assert!(rendered.contains(r#"<script src="/mermaid.js?token=test-token"></script>"#));
        assert!(rendered.contains(r#"<script src="/viewer-media.js?token=test-token"></script>"#));
        assert!(rendered.contains(r#"<script src="/app.js?token=test-token"></script>"#));
        assert!(rendered.contains(r#"data-session-token="test-token""#));
    }

    #[test]
    fn katex_stylesheet_then_references_only_inlined_data_fonts() {
        // Arrange
        let stylesheet = katex_stylesheet();

        // Act
        let font_urls: Vec<&str> = stylesheet
            .split("url(")
            .skip(1)
            .filter_map(|part| part.split(')').next())
            .map(|url_content| url_content.trim().trim_matches('"').trim_matches('\''))
            .collect();

        // Assert
        assert_eq!(
            font_urls.len(),
            20,
            "Expected exactly 20 inlined font URLs in KaTeX stylesheet"
        );
        for url in font_urls {
            assert!(
                url.starts_with("data:font/woff2;base64,"),
                "All fonts in KaTeX CSS must be inlined data: URIs, found: {url}"
            );
        }
    }

    #[test]
    fn unavailable_document_then_explains_how_to_return() {
        // Arrange
        let expected_message = "requested document is not part of this viewing session";

        // Act
        let page = document_unavailable_page(TEST_TOKEN);

        // Assert
        assert!(page.contains("<title>Lens: Document unavailable</title>"));
        assert!(page.contains(expected_message));
        assert!(page.contains(r#"href="/?token=test-token""#));
    }

    #[test]
    fn document_page_then_injects_script_and_stylesheet_tokens_only_in_head_and_body_tags() {
        // Arrange
        let content = "<p>Standard article content.</p>";

        // Act
        let rendered = page("Doc", content.to_owned(), None, TEST_TOKEN);

        // Assert
        assert!(rendered
            .contains(r#"<link rel="stylesheet" href="/document-content.css?token=test-token">"#));
        assert!(rendered.contains(r#"<link rel="stylesheet" href="/app.css?token=test-token">"#));
        assert!(rendered.contains(r#"<script src="/mermaid.js?token=test-token"></script>"#));
        assert!(rendered.contains(r#"<script src="/viewer-media.js?token=test-token"></script>"#));
        assert!(rendered.contains(r#"<script src="/app.js?token=test-token"></script>"#));
        assert!(rendered.contains("<article><p>Standard article content.</p></article>"));
    }

    #[test]
    fn document_page_with_head_token_in_prose_then_does_not_inject_script() {
        // Arrange
        let html = r#"<p>head token in prose: <script src="/diagrams/app.js"></script></p>"#;

        // Act
        let rendered = page("Head Token", html.to_owned(), None, TEST_TOKEN);

        // Assert
        assert!(rendered.contains(r#"<script src="/diagrams/app.js"></script>"#));
        assert!(!rendered.contains(r#"/diagrams/app.js?token="#));
    }

    #[test]
    fn document_page_with_link_tag_in_code_block_then_does_not_inject_stylesheet() {
        // Arrange
        let html = r#"<pre><code><link rel="stylesheet" href="/documents/style.css"></code></pre>"#;

        // Act
        let rendered = page("Code Block", html.to_owned(), None, TEST_TOKEN);

        // Assert
        assert!(rendered.contains(
            r#"<pre><code><link rel="stylesheet" href="/documents/style.css"></code></pre>"#
        ));
        assert!(!rendered.contains("/documents/style.css?token="));
    }

    #[test]
    fn document_page_with_external_links_then_does_not_inject_tokens() {
        // Arrange
        let content = r#"<p><a href="https://example.com/documents/doc.md">External</a></p>"#;

        // Act
        let rendered = page("External", content.to_owned(), None, TEST_TOKEN);

        // Assert
        assert!(rendered.contains(r#"<a href="https://example.com/documents/doc.md">External</a>"#));
        assert!(!rendered.contains("https://example.com/documents/doc.md?token="));
    }

    #[test]
    fn document_page_with_query_and_fragment_in_local_link_then_preserves_both() {
        // Arrange
        let content = r#"<p><a href="/documents/guide.md?view=full#chapter-1">Guide</a></p>"#;

        // Act
        let rendered = page("Query & Fragment", content.to_owned(), None, TEST_TOKEN);

        // Assert
        assert!(
            rendered.contains(r#"href="/documents/guide.md?view=full&token=test-token#chapter-1""#)
        );
    }

    #[test]
    fn document_page_with_apostrophe_entity_in_local_link_then_preserves_entity_and_fragment() {
        // Arrange
        let html = r#"<p><a href="/documents/O&#x27;Reilly.md#intro">Book</a></p>"#;

        // Act
        let rendered = page("Entity Test", html.to_owned(), None, TEST_TOKEN);

        // Assert
        assert!(rendered.contains(r#"href="/documents/O&#x27;Reilly.md?token=test-token#intro""#));
        assert!(!rendered.contains(r#"href="/documents/O&?token="#));
    }

    #[test]
    fn markdown_code_span_with_document_anchor_text_then_page_adds_no_token_to_code() {
        // Arrange
        let markdown = "Here is a code span: `<a href=\"/documents/a.md\">`";
        let root = std::env::current_dir().expect("test root available");
        let document_path = root.join("doc.md");
        let source_links = SourceLinkResolver::new(root);

        // Act
        let rendered = render(
            markdown,
            0,
            "doc.md",
            &document_path,
            &BTreeSet::new(),
            &source_links,
        );
        let html = page("Code Span Test", rendered.html, None, TEST_TOKEN);

        // Assert
        assert!(html.contains("&lt;a href=\"/documents/a.md\"&gt;"));
        assert!(!html.contains("/documents/a.md?token="));
        assert!(!html.contains("/documents/a.md&token="));
    }

    #[test]
    fn markdown_raw_anchor_html_then_page_adds_no_token_to_escaped_text() {
        // Arrange
        let markdown = "Raw HTML: <a href=\"/documents/a.md\">x</a>";
        let root = std::env::current_dir().expect("test root available");
        let document_path = root.join("doc.md");
        let source_links = SourceLinkResolver::new(root);

        // Act
        let rendered = render(
            markdown,
            0,
            "doc.md",
            &document_path,
            &BTreeSet::new(),
            &source_links,
        );
        let html = page("Raw Anchor Test", rendered.html, None, TEST_TOKEN);

        // Assert
        assert!(html.contains("&lt;a href=\"/documents/a.md\"&gt;x&lt;/a&gt;"));
        assert!(!html.contains("/documents/a.md?token="));
        assert!(!html.contains("/documents/a.md&token="));
    }

    #[test]
    fn document_page_then_loads_katex_assets_before_app_assets() {
        // Arrange
        let content = "<p>Formula content</p>";

        // Act
        let rendered = page("Test", content.to_owned(), None, TEST_TOKEN);

        // Assert
        let katex_css_pos = rendered
            .find(r#"href="/katex.css?token=test-token""#)
            .expect("katex css link present");
        let document_content_css_pos = rendered
            .find(r#"href="/document-content.css?token=test-token""#)
            .expect("document content css link present");
        let app_css_pos = rendered
            .find(r#"href="/app.css?token=test-token""#)
            .expect("app css link present");
        assert!(
            katex_css_pos < document_content_css_pos,
            "katex.css should appear before document-content.css"
        );
        assert!(
            document_content_css_pos < app_css_pos,
            "document-content.css should appear before app.css"
        );

        let katex_js_pos = rendered
            .find(r#"src="/katex.js?token=test-token""#)
            .expect("katex js script present");
        let mermaid_js_pos = rendered
            .find(r#"src="/mermaid.js?token=test-token""#)
            .expect("mermaid js script present");
        let viewer_media_js_pos = rendered
            .find(r#"src="/viewer-media.js?token=test-token""#)
            .expect("viewer media js script present");
        let app_js_pos = rendered
            .find(r#"src="/app.js?token=test-token""#)
            .expect("app js script present");
        assert!(
            katex_js_pos < mermaid_js_pos,
            "katex.js should appear before mermaid.js"
        );
        assert!(
            mermaid_js_pos < viewer_media_js_pos,
            "mermaid.js should appear before viewer-media.js"
        );
        assert!(
            viewer_media_js_pos < app_js_pos,
            "viewer-media.js should appear before app.js"
        );
    }

    #[test]
    fn source_page_then_renders_escaped_lines_back_link_and_refresh_attributes() {
        // Arrange
        let file = AuthorizedSourceFile {
            relative_identifier: "src/lib.rs".to_owned(),
            content: "if a < b && b > c {\n    println!(\"ok\");\n}\n".to_owned(),
            line_count: 3,
            byte_size: 42,
            revision: "100:200:42".to_owned(),
        };

        // Act
        let rendered = source_page(&file, TEST_TOKEN);

        // Assert
        assert!(rendered.contains(r#"<meta name="referrer" content="no-referrer">"#));
        assert!(rendered.contains(r#"<link rel="icon" href="data:,">"#));
        assert!(rendered.contains(r#"class="source-view""#));
        assert!(rendered.contains(r#"data-source-path="src/lib.rs""#));
        assert!(rendered.contains(r#"data-source-revision="100:200:42""#));
        assert!(rendered.contains(r#"data-session-token="test-token""#));
        assert!(rendered.contains(r#"href="/?token=test-token">← Documentation</a>"#));
        assert!(rendered.contains("3 lines • 42 B"));
        assert!(rendered.contains(r##"<tr id="L1" class="source-line"><td class="line-num"><a href="#L1">1</a></td><td class="line-code">if a &lt; b &amp;&amp; b &gt; c {</td></tr>"##));
        assert!(!rendered.contains("vscode://"));
        assert!(!rendered.contains("(opens in VS Code)"));
    }

    #[test]
    fn source_page_with_empty_and_crlf_content_then_renders_consistent_rows() {
        // Arrange
        let empty = AuthorizedSourceFile {
            relative_identifier: "empty.txt".to_owned(),
            content: String::new(),
            line_count: 0,
            byte_size: 0,
            revision: "1:0:0".to_owned(),
        };
        let crlf = AuthorizedSourceFile {
            relative_identifier: "crlf.txt".to_owned(),
            content: "alpha\r\nbeta\r\n".to_owned(),
            line_count: 2,
            byte_size: 12,
            revision: "1:0:12".to_owned(),
        };

        // Act
        let empty_html = source_page(&empty, TEST_TOKEN);
        let crlf_html = source_page(&crlf, TEST_TOKEN);

        // Assert
        assert!(empty_html.contains("0 lines • 0 B"));
        assert!(empty_html.contains("<tbody></tbody>"));
        assert!(crlf_html.contains(r##"<tr id="L1" class="source-line"><td class="line-num"><a href="#L1">1</a></td><td class="line-code">alpha</td></tr>"##));
        assert!(crlf_html.contains(r##"<tr id="L2" class="source-line"><td class="line-num"><a href="#L2">2</a></td><td class="line-code">beta</td></tr>"##));
        assert!(!crlf_html.contains('\r'));
    }

    #[test]
    fn source_notice_page_then_renders_notice_and_refresh_attributes() {
        // Arrange
        let message = "File size (10.0 MB) exceeds maximum supported view limit (2.0 MB).";

        // Act
        let rendered = source_notice_page(
            SourceNotice {
                relative_path: "fixtures/huge.bin",
                heading: "File too large to display",
                message,
                revision: "10:20:10485760",
            },
            TEST_TOKEN,
        );

        // Assert
        assert!(rendered.contains(r#"class="source-view source-notice""#));
        assert!(rendered.contains(r#"data-source-path="fixtures/huge.bin""#));
        assert!(rendered.contains(r#"data-source-revision="10:20:10485760""#));
        assert!(rendered.contains(r#"data-session-token="test-token""#));
        assert!(rendered.contains(r#"href="/?token=test-token">← Documentation</a>"#));
        assert!(rendered.contains("<h1>fixtures/huge.bin</h1>"));
        assert!(rendered.contains(message));
    }

    #[test]
    fn near_threshold_oversized_notice_then_includes_exact_bytes_when_rounded_units_match() {
        // Arrange
        let max_allowed = 2 * 1024 * 1024;
        let near_threshold = max_allowed + 1;
        let clearly_larger = 10 * 1024 * 1024;

        // Act
        let near_message = format_oversized_notice_message(near_threshold, max_allowed);
        let large_message = format_oversized_notice_message(clearly_larger, max_allowed);

        // Assert
        assert_ne!(
            near_message,
            "File size (2.0 MB) exceeds maximum supported view limit (2.0 MB)."
        );
        assert_eq!(
            near_message,
            "File size (2.0 MB, 2097153 B) exceeds maximum supported view limit (2.0 MB, 2097152 B)."
        );
        assert_eq!(
            large_message,
            "File size (10.0 MB) exceeds maximum supported view limit (2.0 MB)."
        );
    }
}
