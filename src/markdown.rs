use std::{collections::BTreeSet, fmt::Write as _, path::Path};

use pulldown_cmark::{html, CodeBlockKind, Event, LinkType, Options, Parser, Tag, TagEnd};
use serde_yaml::{Mapping, Value};

use crate::source_link::{encode_route_path, normalize_relative_link, SourceLinkResolver};

#[derive(Clone, Debug)]
pub struct Diagram {
    pub source: String,
}

#[derive(Debug)]
pub struct RenderedDocument {
    pub html: String,
    pub diagrams: Vec<Diagram>,
}

enum InterceptedBlock {
    PlantUml(String),
    Mermaid(String),
    Math(String),
}

impl InterceptedBlock {
    fn buffer_mut(&mut self) -> &mut String {
        match self {
            Self::PlantUml(source) | Self::Mermaid(source) | Self::Math(source) => source,
        }
    }
}

pub(crate) const LENS_OPTIONS: Options = Options::ENABLE_TABLES
    .union(Options::ENABLE_FOOTNOTES)
    .union(Options::ENABLE_STRIKETHROUGH)
    .union(Options::ENABLE_TASKLISTS)
    .union(Options::ENABLE_SMART_PUNCTUATION)
    .union(Options::ENABLE_HEADING_ATTRIBUTES)
    .union(Options::ENABLE_MATH);

#[derive(Clone, Debug)]
pub(crate) struct SectionWrapper<'a> {
    pub(crate) key_id: &'a str,
    pub(crate) state: &'a str,
    pub(crate) level: u8,
}

pub fn render(
    markdown: &str,
    document_id: usize,
    current_document: &str,
    current_document_path: &Path,
    known_documents: &BTreeSet<String>,
    source_links: &SourceLinkResolver,
) -> RenderedDocument {
    let diagram_url_prefix = format!("/diagrams/{document_id}");
    render_markdown_with_hooks(
        markdown,
        |diagram_id| diagram_id.to_string(),
        &diagram_url_prefix,
        |destination| {
            resolve_link(
                destination,
                current_document,
                current_document_path,
                known_documents,
                source_links,
            )
        },
        None,
        &[],
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn render_review_markdown_with_sections(
    markdown: &str,
    current_path: &str,
    snapshot_id: u64,
    diagram_url_prefix: &str,
    diagram_key_for: impl Fn(usize) -> String,
    is_authorized_link: impl Fn(&str) -> bool,
    preamble: Option<SectionWrapper<'_>>,
    headings: &[SectionWrapper<'_>],
) -> RenderedDocument {
    render_markdown_with_hooks(
        markdown,
        diagram_key_for,
        diagram_url_prefix,
        |destination| {
            resolve_review_link(destination, current_path, snapshot_id, &is_authorized_link)
        },
        preamble,
        headings,
    )
}

pub(crate) fn is_section_container_start(tag: &Tag<'_>) -> bool {
    matches!(
        tag,
        Tag::BlockQuote(_) | Tag::List(_) | Tag::Item | Tag::FootnoteDefinition(_)
    )
}

pub(crate) fn is_section_container_end(tag: &TagEnd) -> bool {
    matches!(
        tag,
        TagEnd::BlockQuote(_) | TagEnd::List(_) | TagEnd::Item | TagEnd::FootnoteDefinition
    )
}

fn section_open_html(wrapper: &SectionWrapper<'_>) -> String {
    format!(
        r#"<section class="review-section" data-section-key="{}" data-section-state="{}" data-heading-level="{}">"#,
        escape_html(wrapper.key_id),
        escape_html(wrapper.state),
        wrapper.level,
    )
}

fn render_markdown_with_hooks(
    markdown: &str,
    diagram_key_for: impl Fn(usize) -> String,
    diagram_url_prefix: &str,
    resolve_destination: impl Fn(&str) -> String,
    preamble: Option<SectionWrapper<'_>>,
    headings: &[SectionWrapper<'_>],
) -> RenderedDocument {
    let frontmatter = frontmatter(markdown);
    let parser = Parser::new_ext(frontmatter.body, LENS_OPTIONS).into_offset_iter();
    let mut events = Vec::new();
    let mut diagrams = Vec::new();
    let mut intercepted_block: Option<InterceptedBlock> = None;
    let mut image_depth: usize = 0;
    let mut container_depth: usize = 0;
    let mut heading_index: usize = 0;
    let mut section_open = preamble.is_some();

    for (event, _range) in parser {
        if let Some(block) = intercepted_block.as_mut() {
            match event {
                Event::End(TagEnd::CodeBlock) => match intercepted_block.take().unwrap() {
                    InterceptedBlock::PlantUml(source) => {
                        let diagram_id = diagrams.len();
                        let diagram_key = diagram_key_for(diagram_id);
                        let url = join_diagram_url(diagram_url_prefix, &diagram_key);
                        diagrams.push(Diagram {
                            source: source.clone(),
                        });
                        events.push(Event::Html(
                            diagram_placeholder_with_url(&url, &source).into(),
                        ));
                    }
                    InterceptedBlock::Mermaid(source) => {
                        events.push(Event::Html(mermaid_placeholder(&source).into()));
                    }
                    InterceptedBlock::Math(source) => {
                        events.push(Event::Html(math_block_placeholder(&source).into()));
                    }
                },
                Event::Text(text) | Event::Code(text) => block.buffer_mut().push_str(&text),
                Event::SoftBreak | Event::HardBreak => block.buffer_mut().push('\n'),
                _ => {}
            }
            continue;
        }

        match event {
            Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(language))) => {
                let tag = language.trim();
                if tag.eq_ignore_ascii_case("plantuml") {
                    intercepted_block = Some(InterceptedBlock::PlantUml(String::new()));
                } else if tag.eq_ignore_ascii_case("mermaid") {
                    intercepted_block = Some(InterceptedBlock::Mermaid(String::new()));
                } else if tag.eq_ignore_ascii_case("math") {
                    intercepted_block = Some(InterceptedBlock::Math(String::new()));
                } else {
                    events.push(Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(
                        language,
                    ))));
                }
            }
            Event::Start(ref tag) if is_section_container_start(tag) => {
                container_depth += 1;
                events.push(event);
            }
            Event::End(ref tag_end) if is_section_container_end(tag_end) => {
                container_depth = container_depth.saturating_sub(1);
                events.push(event);
            }
            Event::Start(Tag::Image { .. }) => {
                image_depth += 1;
                events.push(event);
            }
            Event::End(TagEnd::Image) => {
                image_depth = image_depth.saturating_sub(1);
                events.push(event);
            }
            Event::InlineMath(tex) => events.push(if image_depth > 0 {
                Event::Text(format!("${tex}$").into())
            } else {
                Event::Html(
                    format!(
                        r#"<span class="math-inline" data-math-inline>{}</span>"#,
                        escape_html(&tex)
                    )
                    .into(),
                )
            }),
            Event::DisplayMath(tex) => events.push(if image_depth > 0 {
                Event::Text(format!("$${tex}$$").into())
            } else {
                Event::Html(
                    format!(
                        r#"<span class="math-display" data-math-display>{}</span>"#,
                        escape_html(&tex)
                    )
                    .into(),
                )
            }),
            Event::Start(Tag::Link {
                link_type,
                dest_url,
                title,
                id,
            }) => {
                let resolved_destination = if link_type == LinkType::Email {
                    dest_url.to_string()
                } else {
                    resolve_destination(&dest_url)
                };
                events.push(Event::Start(Tag::Link {
                    link_type,
                    dest_url: resolved_destination.into(),
                    title,
                    id,
                }));
            }
            Event::Start(Tag::Table(alignments)) => {
                let width_class = if alignments.len() >= 4 {
                    " markdown-table-wide"
                } else {
                    ""
                };
                events.push(Event::Html(
                    format!(r#"<div class="markdown-table{width_class}" tabindex="0">"#).into(),
                ));
                events.push(Event::Start(Tag::Table(alignments)));
            }
            Event::End(TagEnd::Table) => {
                events.push(Event::End(TagEnd::Table));
                events.push(Event::Html("</div>".into()));
            }
            Event::Start(Tag::Heading {
                level,
                id,
                classes,
                attrs: _,
            }) => {
                if container_depth == 0 {
                    if let Some(wrapper) = headings.get(heading_index) {
                        if section_open {
                            events.push(Event::Html("</section>".into()));
                        }
                        events.push(Event::Html(section_open_html(wrapper).into()));
                        section_open = true;
                        heading_index += 1;
                    }
                }
                events.push(Event::Start(Tag::Heading {
                    level,
                    id,
                    classes,
                    attrs: Vec::new(),
                }));
            }
            Event::Html(value) | Event::InlineHtml(value) => events.push(Event::Text(value)),
            event => events.push(event),
        }
    }

    if section_open {
        events.push(Event::Html("</section>".into()));
    }

    let mut html = match preamble {
        Some(wrapper) => {
            let mut buffer = section_open_html(&wrapper);
            buffer.push_str(&frontmatter.html);
            buffer
        }
        None => frontmatter.html,
    };
    html::push_html(&mut html, events.into_iter());
    RenderedDocument { html, diagrams }
}

struct Frontmatter<'a> {
    body: &'a str,
    html: String,
}

enum FrontmatterBounds {
    None,
    Closed {
        source_start: usize,
        source_end: usize,
        body_start: usize,
    },
    Unclosed,
}

fn frontmatter_bounds(markdown: &str) -> FrontmatterBounds {
    let Some((opening_line, opening_end)) = next_line(markdown, 0) else {
        return FrontmatterBounds::None;
    };
    if opening_line != "---" {
        return FrontmatterBounds::None;
    }

    let mut position = opening_end;
    while let Some((line, line_end)) = next_line(markdown, position) {
        if matches!(line, "---" | "...") {
            return FrontmatterBounds::Closed {
                source_start: opening_end,
                source_end: position,
                body_start: line_end,
            };
        }
        position = line_end;
    }

    FrontmatterBounds::Unclosed
}

pub(crate) fn split_frontmatter_body(markdown: &str) -> (&str, &str) {
    match frontmatter_bounds(markdown) {
        FrontmatterBounds::Closed { body_start, .. } => markdown.split_at(body_start),
        FrontmatterBounds::None | FrontmatterBounds::Unclosed => ("", markdown),
    }
}

fn frontmatter(markdown: &str) -> Frontmatter<'_> {
    match frontmatter_bounds(markdown) {
        FrontmatterBounds::None => Frontmatter {
            body: markdown,
            html: String::new(),
        },
        FrontmatterBounds::Closed {
            source_start,
            source_end,
            body_start,
        } => parsed_frontmatter(&markdown[source_start..source_end], &markdown[body_start..]),
        FrontmatterBounds::Unclosed => Frontmatter {
            body: markdown,
            html: frontmatter_error("A closing `---` or `...` delimiter is required."),
        },
    }
}

fn next_line(source: &str, start: usize) -> Option<(&str, usize)> {
    (start < source.len()).then(|| {
        let remaining = &source[start..];
        let content_end = remaining.find('\n').unwrap_or(remaining.len());
        let line_end = start + content_end;
        let line = source[start..line_end]
            .strip_suffix('\r')
            .unwrap_or(&source[start..line_end]);
        let next_start = if line_end < source.len() {
            line_end + 1
        } else {
            line_end
        };
        (line, next_start)
    })
}

fn parsed_frontmatter<'a>(source: &str, body: &'a str) -> Frontmatter<'a> {
    let html = match serde_yaml::from_str::<Value>(source) {
        Ok(Value::Mapping(metadata)) => metadata_html(&metadata),
        Ok(Value::Null) => empty_metadata_html(),
        Ok(_) => frontmatter_error("YAML frontmatter must be a mapping of metadata fields."),
        Err(error) => frontmatter_error(&error.to_string()),
    };
    Frontmatter { body, html }
}

fn metadata_html(metadata: &Mapping) -> String {
    let mut html = String::from(
        r#"<section class="document-metadata" aria-label="Document metadata"><table><caption>Document metadata</caption><tbody>"#,
    );
    render_metadata_table(metadata, &mut html);
    html.push_str("</tbody></table></section>");
    html
}

fn empty_metadata_html() -> String {
    r#"<section class="document-metadata" aria-label="Document metadata"><table><caption>Document metadata</caption><tbody><tr><td class="document-metadata-empty" colspan="4">No metadata fields were supplied.</td></tr></tbody></table></section>"#.to_owned()
}

fn render_metadata_table(metadata: &Mapping, html: &mut String) {
    let mut fields = metadata.iter();
    while let Some((key, value)) = fields.next() {
        html.push_str("<tr>");
        let second_field = fields.next();
        render_metadata_table_field(key, value, second_field.is_none(), html);
        if let Some((second_key, second_value)) = second_field {
            render_metadata_table_field(second_key, second_value, false, html);
        }
        html.push_str("</tr>");
    }
}

fn render_metadata_table_field(
    key: &Value,
    value: &Value,
    spans_remaining_columns: bool,
    html: &mut String,
) {
    write!(
        html,
        "<th scope=\"row\">{}</th><td{}>",
        escape_html(&metadata_key(key)),
        if spans_remaining_columns {
            " colspan=\"3\""
        } else {
            ""
        },
    )
    .expect("writing metadata markup to a string cannot fail");
    render_metadata_value(value, html);
    html.push_str("</td>");
}

fn render_metadata_mapping(metadata: &Mapping, html: &mut String) {
    for (key, value) in metadata {
        write!(
            html,
            "<div><dt>{}</dt><dd>",
            escape_html(&metadata_key(key))
        )
        .expect("writing metadata markup to a string cannot fail");
        render_metadata_value(value, html);
        html.push_str("</dd></div>");
    }
}

fn metadata_key(key: &Value) -> String {
    match key {
        Value::Null => "null".to_owned(),
        Value::Bool(value) => value.to_string(),
        Value::Number(value) => value.to_string(),
        Value::String(value) => value.clone(),
        Value::Sequence(_) | Value::Mapping(_) => "complex key".to_owned(),
        Value::Tagged(tagged) => metadata_key(&tagged.value),
    }
}

fn render_metadata_value(value: &Value, html: &mut String) {
    match value {
        Value::Null => html.push_str("None"),
        Value::Bool(value) => html.push_str(&value.to_string()),
        Value::Number(value) => html.push_str(&value.to_string()),
        Value::String(value) => html.push_str(&escape_html(value)),
        Value::Sequence(values) => {
            html.push_str("<ul>");
            for value in values {
                html.push_str("<li>");
                render_metadata_value(value, html);
                html.push_str("</li>");
            }
            html.push_str("</ul>");
        }
        Value::Mapping(values) => {
            html.push_str("<dl>");
            render_metadata_mapping(values, html);
            html.push_str("</dl>");
        }
        Value::Tagged(tagged) => render_metadata_value(&tagged.value, html),
    }
}

fn frontmatter_error(problem: &str) -> String {
    format!(
        r#"<aside class="frontmatter-error" role="alert"><p><strong>Could not parse YAML frontmatter.</strong></p><p>{}</p><p>Fix the YAML between the opening and closing delimiters.</p></aside>"#,
        escape_html(problem),
    )
}

pub fn render_standalone_plantuml(document_id: usize, source: &str) -> RenderedDocument {
    let url = format!("/diagrams/{document_id}/0");
    RenderedDocument {
        html: format!(
            r#"<p class="standalone-plantuml">Standalone PlantUML file.</p>{}"#,
            diagram_placeholder_with_url(&url, source)
        ),
        diagrams: vec![Diagram {
            source: source.to_owned(),
        }],
    }
}

pub(crate) fn render_review_standalone_plantuml(
    diagram_url_prefix: &str,
    diagram_key: &str,
    source: &str,
) -> RenderedDocument {
    let url = join_diagram_url(diagram_url_prefix, diagram_key);
    RenderedDocument {
        html: diagram_placeholder_with_url(&url, source),
        diagrams: vec![Diagram {
            source: source.to_owned(),
        }],
    }
}

fn join_diagram_url(prefix: &str, key: &str) -> String {
    format!("{}/{key}", prefix.trim_end_matches('/'))
}

fn diagram_placeholder_with_url(url: &str, source: &str) -> String {
    format!(
        r#"<figure class="diagram" data-diagram-container><img src="{}" alt="Rendered PlantUML diagram" data-diagram><p class="diagram-error" hidden>PlantUML rendering failed. The source is shown below.</p><button type="button" data-diagram-retry hidden>Retry diagram rendering</button><details class="diagram-source"><summary>PlantUML source</summary><pre><code>{}</code></pre></details></figure>"#,
        escape_html(url),
        escape_html(source),
    )
}

fn mermaid_placeholder(source: &str) -> String {
    format!(
        r#"<figure class="diagram mermaid-diagram" data-mermaid-container><div class="mermaid-target"></div><a class="diagram-open-link" data-mermaid-open target="_blank" rel="noopener noreferrer" hidden>Open SVG</a><p class="diagram-error" hidden>Mermaid rendering failed. The source is shown below.</p><details class="diagram-source"><summary>Mermaid source</summary><pre><code>{}</code></pre></details></figure>"#,
        escape_html(source),
    )
}

fn math_block_placeholder(source: &str) -> String {
    format!(
        r#"<div class="math-block" data-math-block><div class="math-target"></div><p class="math-error" hidden>Formula rendering failed. The source is shown below.</p><details class="math-source"><summary>Formula source</summary><pre><code>{}</code></pre></details></div>"#,
        escape_html(source),
    )
}

fn resolve_link(
    destination: &str,
    current_document: &str,
    current_document_path: &Path,
    known_documents: &BTreeSet<String>,
    source_links: &SourceLinkResolver,
) -> String {
    let (path, suffix) = split_link_suffix(destination);
    if path.is_empty() {
        return destination.to_owned();
    }

    if let Some(candidate) = normalize_relative_link(current_document, path) {
        if known_documents.contains(&candidate) {
            return format!("/documents/{}{suffix}", encode_route_path(&candidate));
        }
    }

    let Some((relative_id, canonical_path)) =
        source_links.resolve_relative_path(current_document_path, path)
    else {
        return destination.to_owned();
    };

    if crate::target::document_kind(&canonical_path).is_some() {
        return format!("/documents/{}{suffix}", encode_route_path(&relative_id));
    }

    if is_valid_source_suffix(suffix) {
        return format!("/source/{}{suffix}", encode_route_path(&relative_id));
    }

    destination.to_owned()
}

fn resolve_review_link(
    destination: &str,
    current_path: &str,
    snapshot_id: u64,
    is_authorized_link: impl Fn(&str) -> bool,
) -> String {
    let (path, suffix) = split_link_suffix(destination);
    if path.is_empty() {
        return destination.to_owned();
    }

    let Some(candidate) = normalize_relative_link(current_path, path) else {
        return destination.to_owned();
    };
    if !is_authorized_link(&candidate) {
        return destination.to_owned();
    }

    let encoded = encode_route_path(&candidate);
    if crate::target::document_kind(Path::new(&candidate)).is_some()
        || is_valid_source_suffix(suffix)
    {
        return format!(
            "/review/view/{encoded}{}",
            with_snapshot_query(suffix, snapshot_id)
        );
    }

    destination.to_owned()
}

fn with_snapshot_query(suffix: &str, snapshot_id: u64) -> String {
    let fragment = suffix.find('#').map_or("", |pos| &suffix[pos..]);
    format!("?snapshot_id={snapshot_id}{fragment}")
}

fn is_valid_source_suffix(suffix: &str) -> bool {
    if suffix.is_empty() {
        return true;
    }
    let Some(fragment) = suffix.strip_prefix("#L") else {
        return false;
    };
    if let Some((start, end)) = fragment.split_once("-L") {
        let Some(start) = parse_positive_line_number(start) else {
            return false;
        };
        let Some(end) = parse_positive_line_number(end) else {
            return false;
        };
        return start <= end;
    }
    parse_positive_line_number(fragment).is_some()
}

fn parse_positive_line_number(value: &str) -> Option<u32> {
    if value.is_empty() || !value.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    value.parse::<u32>().ok().filter(|line| *line >= 1)
}

fn split_link_suffix(destination: &str) -> (&str, &str) {
    let suffix_start = destination
        .char_indices()
        .find_map(|(index, character)| matches!(character, '#' | '?').then_some(index));
    match suffix_start {
        Some(index) => destination.split_at(index),
        None => (destination, ""),
    }
}

pub fn escape_html_into(value: &str, output: &mut String) {
    for character in value.chars() {
        match character {
            '&' => output.push_str("&amp;"),
            '<' => output.push_str("&lt;"),
            '>' => output.push_str("&gt;"),
            '"' => output.push_str("&quot;"),
            '\'' => output.push_str("&#x27;"),
            _ => output.push(character),
        }
    }
}

pub fn escape_html(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    escape_html_into(value, &mut escaped);
    escaped
}

#[cfg(test)]
mod tests {
    use std::{collections::BTreeSet, fs, path::PathBuf};

    use super::{
        render, render_review_markdown_with_sections, render_review_standalone_plantuml,
        render_standalone_plantuml, RenderedDocument,
    };
    use crate::source_link::SourceLinkResolver;

    fn render_review_markdown(
        markdown: &str,
        current_path: &str,
        snapshot_id: u64,
        diagram_url_prefix: &str,
        diagram_key_for: impl Fn(usize) -> String,
        is_authorized_link: impl Fn(&str) -> bool,
    ) -> RenderedDocument {
        render_review_markdown_with_sections(
            markdown,
            current_path,
            snapshot_id,
            diagram_url_prefix,
            diagram_key_for,
            is_authorized_link,
            None,
            &[],
        )
    }

    fn render_test(
        markdown: &str,
        document_id: usize,
        current_document: &str,
        known_documents: &BTreeSet<String>,
    ) -> RenderedDocument {
        let document_root = std::env::current_dir().expect("test root should be available");
        let current_document_path = document_root.join(current_document);
        let source_links = SourceLinkResolver::new(document_root);
        render(
            markdown,
            document_id,
            current_document,
            &current_document_path,
            known_documents,
            &source_links,
        )
    }

    #[test]
    fn plantuml_block_then_adds_document_scoped_diagram_endpoint() {
        // Arrange
        let markdown = "```plantuml\n@startuml\nAlice -> Bob: hello\n@enduml\n```";

        // Act
        let document = render_test(markdown, 3, "guides/intro.md", &BTreeSet::new());

        // Assert
        assert_eq!(document.diagrams.len(), 1);
        assert!(document.html.contains("src=\"/diagrams/3/0\""));
        assert_eq!(
            document.diagrams[0].source,
            "@startuml\nAlice -> Bob: hello\n@enduml\n"
        );
    }

    #[test]
    fn plantuml_block_then_omits_rendering_disable_status() {
        // Arrange
        let markdown = "```plantuml\n@startuml\nAlice -> Bob: server\n@enduml\n```";

        // Act
        let document = render_test(markdown, 0, "document.md", &BTreeSet::new());

        // Assert
        assert!(document.html.contains("src=\"/diagrams/0/0\""));
        assert!(!document.html.contains("data-diagram-disabled"));
        assert!(!document
            .html
            .contains("PlantUML rendering is disabled for this viewing session."));
    }

    #[test]
    fn standalone_plantuml_source_then_renders_a_document_scoped_diagram() {
        // Arrange
        let source = "@startuml\nAlice -> Bob: standalone\n@enduml";

        // Act
        let document = render_standalone_plantuml(2, source);

        // Assert
        assert_eq!(document.diagrams.len(), 1);
        assert_eq!(document.diagrams[0].source, source);
        assert!(document.html.contains("Standalone PlantUML file."));
        assert!(document.html.contains("src=\"/diagrams/2/0\""));
    }

    #[test]
    fn known_relative_markdown_link_then_targets_document_route() {
        // Arrange
        let markdown = "[Read the overview](../README.md#install)";
        let known_documents =
            BTreeSet::from(["README.md".to_owned(), "guides/intro.md".to_owned()]);

        // Act
        let document = render_test(markdown, 0, "guides/intro.md", &known_documents);

        // Assert
        assert!(document
            .html
            .contains("href=\"/documents/README.md#install\""));
        assert!(!document.html.contains("source-link-indicator"));
    }

    #[test]
    fn known_relative_plantuml_link_then_targets_document_route() {
        // Arrange
        let markdown = "[Architecture](../architecture.puml)";
        let known_documents =
            BTreeSet::from(["architecture.puml".to_owned(), "guides/intro.md".to_owned()]);

        // Act
        let document = render_test(markdown, 0, "guides/intro.md", &known_documents);

        // Assert
        assert!(document
            .html
            .contains("href=\"/documents/architecture.puml\""));
        assert!(!document.html.contains("source-link-indicator"));
    }

    #[test]
    fn relative_source_link_then_rewrites_to_source_route_without_vscode_indicator() {
        // Arrange
        let root = temporary_source_link_root("relative-source");
        let document_path = root.join("docs/design.md");
        let source_path = root.join("src/lib.rs");
        let spaced_path = root.join("src/example file.rs");
        fs::create_dir_all(source_path.parent().expect("source should have a parent"))
            .expect("source directory should be created");
        fs::create_dir_all(
            document_path
                .parent()
                .expect("document should have a parent"),
        )
        .expect("document directory should be created");
        fs::write(&document_path, "# Design").expect("document should be created");
        fs::write(&source_path, "source").expect("source should be created");
        fs::write(spaced_path, "spaced").expect("spaced source should be created");
        let document_path = fs::canonicalize(document_path).expect("document should canonicalize");
        let source_links =
            SourceLinkResolver::new(fs::canonicalize(&root).expect("root should canonicalize"));

        // Act
        let document = render(
            "[Source](../src/lib.rs) [Spaced](../src/example%20file.rs)",
            0,
            "docs/design.md",
            &document_path,
            &BTreeSet::from(["docs/design.md".to_owned()]),
            &source_links,
        );

        // Assert
        assert!(document.html.contains(r#"href="/source/src/lib.rs""#));
        assert!(document
            .html
            .contains(r#"href="/source/src/example%20file.rs""#));
        assert!(!document.html.contains("vscode://"));
        assert!(!document.html.contains("source-link-indicator"));
        assert!(!document.html.contains("(opens in VS Code)"));
        fs::remove_dir_all(root).expect("source-link fixture should be removable");
    }

    #[cfg(unix)]
    #[test]
    fn posix_colon_source_link_then_rewrites_to_percent_encoded_source_route() {
        // Arrange
        let root = temporary_source_link_root("posix-colon-source");
        let document_path = root.join("docs/design.md");
        let sibling_colon_path = root.join("docs/report:section");
        let parent_colon_path = root.join("report:section");
        fs::create_dir_all(
            document_path
                .parent()
                .expect("document should have a parent"),
        )
        .expect("document directory should be created");
        fs::write(&document_path, "# Design").expect("document should be created");
        fs::write(sibling_colon_path, "sibling").expect("sibling colon source should be created");
        fs::write(parent_colon_path, "parent").expect("parent colon source should be created");
        let document_path = fs::canonicalize(document_path).expect("document should canonicalize");
        let source_links =
            SourceLinkResolver::new(fs::canonicalize(&root).expect("root should canonicalize"));

        // Act
        let document = render(
            "[Sibling](./report:section) [Parent](../report:section)",
            0,
            "docs/design.md",
            &document_path,
            &BTreeSet::from(["docs/design.md".to_owned()]),
            &source_links,
        );

        // Assert
        assert!(document
            .html
            .contains(r#"href="/source/docs/report%3Asection""#));
        assert!(document.html.contains(r#"href="/source/report%3Asection""#));
        fs::remove_dir_all(root).expect("source-link fixture should be removable");
    }

    #[test]
    fn source_link_with_line_and_range_fragments_then_preserves_fragment_on_source_route() {
        // Arrange
        let root = temporary_source_link_root("suffix");
        let document_path = root.join("docs/design.md");
        let source_path = root.join("src/lib.rs");
        fs::create_dir_all(source_path.parent().expect("source should have a parent"))
            .expect("source directory should be created");
        fs::create_dir_all(
            document_path
                .parent()
                .expect("document should have a parent"),
        )
        .expect("document directory should be created");
        fs::write(&document_path, "# Design").expect("document should be created");
        fs::write(&source_path, "source").expect("source should be created");
        let document_path = fs::canonicalize(document_path).expect("document should canonicalize");
        let source_links =
            SourceLinkResolver::new(fs::canonicalize(&root).expect("root should canonicalize"));

        // Act
        let document = render(
            "[Line](../src/lib.rs#L10) [Range](../src/lib.rs#L10-L20)",
            0,
            "docs/design.md",
            &document_path,
            &BTreeSet::from(["docs/design.md".to_owned()]),
            &source_links,
        );

        // Assert
        assert!(document.html.contains(r#"href="/source/src/lib.rs#L10""#));
        assert!(document
            .html
            .contains(r#"href="/source/src/lib.rs#L10-L20""#));
        assert!(!document.html.contains("vscode://"));
        assert!(!document.html.contains("source-link-indicator"));
        fs::remove_dir_all(root).expect("source-link fixture should be removable");
    }

    #[test]
    fn source_link_with_invalid_line_or_inverted_range_then_preserves_authored_destination() {
        // Arrange
        let root = temporary_source_link_root("invalid-line");
        let document_path = root.join("docs/design.md");
        let source_path = root.join("src/lib.rs");
        fs::create_dir_all(source_path.parent().expect("source should have a parent"))
            .expect("source directory should be created");
        fs::create_dir_all(
            document_path
                .parent()
                .expect("document should have a parent"),
        )
        .expect("document directory should be created");
        fs::write(&document_path, "# Design").expect("document should be created");
        fs::write(&source_path, "source").expect("source should be created");
        let document_path = fs::canonicalize(document_path).expect("document should canonicalize");
        let source_links =
            SourceLinkResolver::new(fs::canonicalize(&root).expect("root should canonicalize"));

        // Act
        let document = render(
            "[Zero](../src/lib.rs#L0) [Malformed](../src/lib.rs#Lx) [Inverted](../src/lib.rs#L60-L42) [Query](../src/lib.rs?raw=1)",
            0,
            "docs/design.md",
            &document_path,
            &BTreeSet::from(["docs/design.md".to_owned()]),
            &source_links,
        );

        // Assert
        assert!(document.html.contains("href=\"../src/lib.rs#L0\""));
        assert!(document.html.contains("href=\"../src/lib.rs#Lx\""));
        assert!(document.html.contains("href=\"../src/lib.rs#L60-L42\""));
        assert!(document.html.contains("href=\"../src/lib.rs?raw=1\""));
        assert!(!document.html.contains("source-link-indicator"));
        fs::remove_dir_all(root).expect("source-link fixture should be removable");
    }

    #[test]
    fn known_markdown_document_then_retains_documents_route_precedence() {
        // Arrange
        let root = temporary_source_link_root("known-doc-precedence");
        let document_path = root.join("guides/intro.md");
        let readme_path = root.join("README.md");
        fs::create_dir_all(
            document_path
                .parent()
                .expect("document should have a parent"),
        )
        .expect("document directory should be created");
        fs::write(&document_path, "# Intro").expect("document should be created");
        fs::write(readme_path, "# Readme").expect("readme should be created");
        let document_path = fs::canonicalize(document_path).expect("document should canonicalize");
        let source_links =
            SourceLinkResolver::new(fs::canonicalize(&root).expect("root should canonicalize"));

        // Act
        let document = render(
            "[Read the overview](../README.md#install)",
            0,
            "guides/intro.md",
            &document_path,
            &BTreeSet::from(["README.md".to_owned(), "guides/intro.md".to_owned()]),
            &source_links,
        );

        // Assert
        assert!(document
            .html
            .contains(r#"href="/documents/README.md#install""#));
        assert!(!document.html.contains("/source/"));
        fs::remove_dir_all(root).expect("source-link fixture should be removable");
    }

    #[test]
    fn newly_created_markdown_and_plantuml_files_then_rewrite_to_documents_route() {
        // Arrange
        let root = temporary_source_link_root("newly-created-docs");
        let document_path = root.join("docs/design.md");
        let new_md_path = root.join("docs/requirements/host-selection.md");
        let new_puml_path = root.join("diagrams/new flow.puml");
        fs::create_dir_all(new_md_path.parent().expect("new md parent"))
            .expect("requirements directory should be created");
        fs::create_dir_all(new_puml_path.parent().expect("new puml parent"))
            .expect("diagrams directory should be created");
        fs::write(&document_path, "# Design").expect("document should be created");
        fs::write(new_md_path, "# Host Selection").expect("new md should be created");
        fs::write(new_puml_path, "@startuml\n@enduml").expect("new puml should be created");
        let document_path = fs::canonicalize(document_path).expect("document should canonicalize");
        let source_links =
            SourceLinkResolver::new(fs::canonicalize(&root).expect("root should canonicalize"));

        // Act
        let document = render(
            "[Host](requirements/host-selection.md#overview) [Flow](../diagrams/new%20flow.puml?view=1)",
            0,
            "docs/design.md",
            &document_path,
            &BTreeSet::from(["docs/design.md".to_owned()]),
            &source_links,
        );

        // Assert
        assert!(document
            .html
            .contains(r#"href="/documents/docs/requirements/host-selection.md#overview""#));
        assert!(document
            .html
            .contains(r#"href="/documents/diagrams/new%20flow.puml?view=1""#));
        assert!(!document.html.contains("/source/"));
        assert!(!document.html.contains("source-link-indicator"));
        fs::remove_dir_all(root).expect("source-link fixture should be removable");
    }

    #[test]
    fn email_autolink_with_colliding_source_file_then_preserves_email_destination() {
        // Arrange
        let root = temporary_source_link_root("email");
        let document_path = root.join("docs/design.md");
        let colliding_source_path = root.join("docs/team@example.com");
        fs::create_dir_all(
            document_path
                .parent()
                .expect("document should have a parent"),
        )
        .expect("document directory should be created");
        fs::write(&document_path, "# Design").expect("document should be created");
        fs::write(colliding_source_path, "source").expect("colliding source should be created");
        let document_path = fs::canonicalize(document_path).expect("document should canonicalize");
        let source_links =
            SourceLinkResolver::new(fs::canonicalize(&root).expect("root should canonicalize"));

        // Act
        let document = render(
            "<team@example.com>",
            0,
            "docs/design.md",
            &document_path,
            &BTreeSet::from(["docs/design.md".to_owned()]),
            &source_links,
        );

        // Assert
        assert!(document.html.contains("href=\"mailto:team@example.com\""));
        assert!(!document.html.contains("vscode://"));
        assert!(!document.html.contains("source-link-indicator"));
        fs::remove_dir_all(root).expect("source-link fixture should be removable");
    }

    #[test]
    fn unknown_or_external_link_then_preserves_original_destination() {
        // Arrange
        let markdown = "[Unknown](../../secret.md) [External](https://example.com/guide.md)";
        let known_documents = BTreeSet::from(["guides/intro.md".to_owned()]);

        // Act
        let document = render_test(markdown, 0, "guides/intro.md", &known_documents);

        // Assert
        assert!(document.html.contains("href=\"../../secret.md\""));
        assert!(document
            .html
            .contains("href=\"https://example.com/guide.md\""));
    }

    #[test]
    fn other_fenced_block_then_remains_code_block() {
        // Arrange
        let markdown = "```rust\nlet answer = 42;\n```";

        // Act
        let document = render_test(markdown, 0, "document.md", &BTreeSet::new());

        // Assert
        assert!(document.diagrams.is_empty());
        assert!(document.html.contains("language-rust"));
        assert!(document.html.contains("let answer = 42;"));
    }

    #[test]
    fn raw_html_then_is_escaped() {
        // Arrange
        let markdown = "<script>alert('unsafe')</script>";

        // Act
        let document = render_test(markdown, 0, "document.md", &BTreeSet::new());

        // Assert
        assert!(!document.html.contains("<script>"));
        assert!(document.html.contains("&lt;script&gt;"));
    }

    #[test]
    fn valid_frontmatter_then_renders_nested_metadata_before_markdown_body() {
        // Arrange
        let markdown = "---\ntitle: Lens guide\nauthor: Ada\ntags:\n  - rust\n  - docs\npublication:\n  audience: maintainers\n---\n# Guide\n\nBody text.";

        // Act
        let document = render_test(markdown, 0, "guide.md", &BTreeSet::new());

        // Assert
        assert!(document.html.contains("class=\"document-metadata\""));
        assert!(document
            .html
            .contains("<caption>Document metadata</caption>"));
        assert!(document
            .html
            .contains("<th scope=\"row\">title</th><td>Lens guide</td>"));
        assert!(document.html.contains("<li>rust</li>"));
        assert!(document.html.contains(">audience</dt><dd>maintainers</dd>"));
        assert!(document.html.contains("<h1>Guide</h1>"));
        assert!(!document.html.contains("<hr"));
    }

    #[test]
    fn alternate_frontmatter_delimiter_then_excludes_metadata_from_markdown_body() {
        // Arrange
        let markdown = "---\ntitle: Alternate delimiter\n...\n# Guide";

        // Act
        let document = render_test(markdown, 0, "guide.md", &BTreeSet::new());

        // Assert
        assert!(document
            .html
            .contains("<th scope=\"row\">title</th><td colspan=\"3\">Alternate delimiter</td>"));
        assert!(document.html.contains("<h1>Guide</h1>"));
        assert!(!document.html.contains("<p>title: Alternate delimiter</p>"));
    }

    #[test]
    fn malformed_frontmatter_then_shows_actionable_error_and_renders_body() {
        // Arrange
        let markdown = "---\ntitle: [missing bracket\n---\n# Guide";

        // Act
        let document = render_test(markdown, 0, "guide.md", &BTreeSet::new());

        // Assert
        assert!(document.html.contains("class=\"frontmatter-error\""));
        assert!(document.html.contains("Could not parse YAML frontmatter."));
        assert!(document
            .html
            .contains("Fix the YAML between the opening and closing delimiters."));
        assert!(document.html.contains("<h1>Guide</h1>"));
    }

    #[test]
    fn unknown_nested_frontmatter_value_then_escapes_its_html() {
        // Arrange
        let markdown = "---\ncustom:\n  note: <unsafe>\n---\n# Guide";

        // Act
        let document = render_test(markdown, 0, "guide.md", &BTreeSet::new());

        // Assert
        assert!(document
            .html
            .contains("<th scope=\"row\">custom</th><td colspan=\"3\"><dl>"));
        assert!(document.html.contains("&lt;unsafe&gt;"));
        assert!(!document.html.contains("<unsafe>"));
    }

    #[test]
    fn unclosed_frontmatter_then_explains_delimiter_and_preserves_document_source() {
        // Arrange
        let markdown = "---\ntitle: Unclosed metadata\n# Guide";

        // Act
        let document = render_test(markdown, 0, "guide.md", &BTreeSet::new());

        // Assert
        assert!(document
            .html
            .contains("A closing `---` or `...` delimiter is required."));
        assert!(document.html.contains("title: Unclosed metadata"));
        assert!(document.html.contains("<h1>Guide</h1>"));
    }

    #[test]
    fn plantuml_source_with_html_then_escapes_source_in_fallback() {
        // Arrange
        let markdown = "```plantuml\nAlice -> Bob: <unsafe>\n```";

        // Act
        let document = render_test(markdown, 0, "document.md", &BTreeSet::new());

        // Assert
        assert!(document.html.contains("&lt;unsafe&gt;"));
    }

    #[test]
    fn mermaid_block_then_emits_mermaid_placeholder_and_no_server_diagram() {
        // Arrange
        let markdown = "```mermaid\ngraph TD;\nA-->B;\n```";

        // Act
        let document = render_test(markdown, 0, "document.md", &BTreeSet::new());

        // Assert
        assert_eq!(document.diagrams.len(), 0);
        assert!(document.html.contains(r#"class="diagram mermaid-diagram""#));
        assert!(document.html.contains(r#"data-mermaid-container"#));
        assert!(document
            .html
            .contains(r#"<div class="mermaid-target"></div>"#));
        assert!(document
            .html
            .contains(r#"<p class="diagram-error" hidden>Mermaid rendering failed. The source is shown below.</p>"#));
        assert!(document
            .html
            .contains(r#"<details class="diagram-source"><summary>Mermaid source</summary><pre><code>graph TD;"#));
        assert!(document.html.contains("A--&gt;B;"));
    }

    #[test]
    fn mermaid_block_with_mixed_case_language_then_emits_mermaid_placeholder() {
        // Arrange
        let markdown = "```MeRmAiD\nflowchart LR\nStart --> Stop\n```";

        // Act
        let document = render_test(markdown, 0, "document.md", &BTreeSet::new());

        // Assert
        assert!(document.html.contains(r#"class="diagram mermaid-diagram""#));
        assert!(document.html.contains("flowchart LR"));
    }

    #[test]
    fn mermaid_source_with_html_then_escapes_source_in_details() {
        // Arrange
        let markdown = "```mermaid\ngraph TD;\nA[<div id=\"danger\">] --> B;\n```";

        // Act
        let document = render_test(markdown, 0, "document.md", &BTreeSet::new());

        // Assert
        assert!(document.html.contains("&lt;div id=&quot;danger&quot;&gt;"));
        assert!(!document.html.contains("<div id=\"danger\">"));
    }

    #[test]
    fn mixed_plantuml_and_mermaid_document_then_emits_both_diagram_types() {
        // Arrange
        let markdown = "# System\n\n```plantuml\n@startuml\nnode Server\n@enduml\n```\n\n```mermaid\nsequenceDiagram\nClient->>Server: ping\n```";

        // Act
        let document = render_test(markdown, 1, "doc.md", &BTreeSet::new());

        // Assert
        assert_eq!(document.diagrams.len(), 1);
        assert!(document.html.contains(r#"src="/diagrams/1/0""#));
        assert!(document.html.contains(r#"class="diagram mermaid-diagram""#));
        assert!(document.html.contains("Client-&gt;&gt;Server: ping"));
    }

    #[test]
    fn mermaid_block_then_emits_open_svg_link_in_placeholder() {
        // Arrange
        let markdown = "```mermaid\ngraph TD;\nA-->B;\n```";

        // Act
        let document = render_test(markdown, 0, "document.md", &BTreeSet::new());

        // Assert
        assert!(document.html.contains(
            r#"<a class="diagram-open-link" data-mermaid-open target="_blank" rel="noopener noreferrer" hidden>Open SVG</a>"#
        ));
    }

    #[test]
    fn mixed_plantuml_and_mermaid_document_then_emits_open_svg_only_on_mermaid() {
        // Arrange
        let markdown = "# System\n\n```plantuml\n@startuml\nnode Server\n@enduml\n```\n\n```mermaid\nsequenceDiagram\nClient->>Server: ping\n```";

        // Act
        let document = render_test(markdown, 1, "doc.md", &BTreeSet::new());

        // Assert
        assert_eq!(document.diagrams.len(), 1);
        assert!(document.html.contains(r#"src="/diagrams/1/0""#));
        assert!(document.html.contains(r#"data-diagram"#));
        assert!(document.html.contains(
            r#"<a class="diagram-open-link" data-mermaid-open target="_blank" rel="noopener noreferrer" hidden>Open SVG</a>"#
        ));
        assert_eq!(document.html.matches("diagram-open-link").count(), 1);
        assert_eq!(document.html.matches("data-mermaid-open").count(), 1);
    }

    #[test]
    fn raw_inline_html_and_html_block_then_escape_verbatim() {
        // Arrange
        let markdown = "text <img src=x onerror=alert(1)> text\n\n<div onclick=\"x\">hi</div>";

        // Act
        let document = render_test(markdown, 0, "document.md", &BTreeSet::new());

        // Assert
        assert!(!document.html.contains("<img"));
        assert!(document.html.contains("&lt;img src=x onerror=alert(1)&gt;"));
        assert!(!document.html.contains("<div onclick"));
        assert!(document
            .html
            .contains("&lt;div onclick=\"x\"&gt;hi&lt;/div&gt;"));
    }

    #[test]
    fn inline_raw_html_then_is_escaped() {
        // Arrange
        let markdown = "text <img src=x onerror=alert(1)> text";

        // Act
        let document = render_test(markdown, 0, "document.md", &BTreeSet::new());

        // Assert
        assert!(!document.html.contains("<img"));
        assert!(document.html.contains("&lt;img src=x onerror=alert(1)&gt;"));
    }

    #[test]
    fn block_raw_html_with_event_handler_then_is_escaped() {
        // Arrange
        let markdown = "<div onclick=\"x\">hi</div>";

        // Act
        let document = render_test(markdown, 0, "document.md", &BTreeSet::new());

        // Assert
        assert!(!document.html.contains("<div onclick"));
        assert!(document
            .html
            .contains("&lt;div onclick=\"x\"&gt;hi&lt;/div&gt;"));
    }

    #[test]
    fn raw_script_tag_in_markdown_then_is_escaped() {
        // Arrange
        let markdown = "<script>alert('unsafe')</script>";

        // Act
        let document = render_test(markdown, 0, "document.md", &BTreeSet::new());

        // Assert
        assert!(!document.html.contains("<script>"));
        assert!(document
            .html
            .contains("&lt;script&gt;alert('unsafe')&lt;/script&gt;"));
    }

    #[test]
    fn forged_math_span_in_raw_markdown_then_is_escaped() {
        // Arrange
        let markdown = "Inline <span data-math-inline>x</span> math";

        // Act
        let document = render_test(markdown, 0, "document.md", &BTreeSet::new());

        // Assert
        assert!(!document.html.contains("<span data-math-inline>"));
        assert!(document
            .html
            .contains("&lt;span data-math-inline&gt;x&lt;/span&gt;"));
    }

    #[test]
    fn heading_attribute_block_with_custom_attributes_then_keeps_only_id_and_classes() {
        // Arrange
        let markdown =
            "# Title {onclick=alert(1) style=position:fixed data-diagram href=/documents/a.md}";

        // Act
        let document = render_test(markdown, 0, "document.md", &BTreeSet::new());

        // Assert
        assert!(!document.html.contains("onclick"));
        assert!(!document.html.contains("style"));
        assert!(!document.html.contains("data-diagram"));
        assert!(!document.html.contains("href"));
        assert!(document.html.contains("<h1>Title</h1>"));
    }

    #[test]
    fn subscript_and_superscript_markers_then_render_literally() {
        // Arrange
        let markdown = "~sub~ and ^sup^ and H~2~O, x^2^";

        // Act
        let document = render_test(markdown, 0, "document.md", &BTreeSet::new());

        // Assert
        assert!(!document.html.contains("<sub>"));
        assert!(!document.html.contains("<sup>"));
        assert!(document.html.contains("<del>sub</del>"));
        assert!(document.html.contains("^sup^ and H~2~O, x^2^"));
    }

    #[test]
    fn wikilink_syntax_then_renders_literally() {
        // Arrange
        let markdown = "[[Page]]";

        // Act
        let document = render_test(markdown, 0, "document.md", &BTreeSet::new());

        // Assert
        assert!(!document.html.contains("<a"));
        assert!(document.html.contains("[[Page]]"));
    }

    #[test]
    fn definition_list_syntax_then_renders_no_definition_list() {
        // Arrange
        let markdown = "Term\n: definition";

        // Act
        let document = render_test(markdown, 0, "document.md", &BTreeSet::new());

        // Assert
        assert!(!document.html.contains("<dl>"));
        assert!(!document.html.contains("<dt>"));
        assert!(!document.html.contains("<dd>"));
    }

    #[test]
    fn gfm_alert_marker_then_renders_plain_blockquote() {
        // Arrange
        let markdown = "> [!NOTE]\n> text";

        // Act
        let document = render_test(markdown, 0, "document.md", &BTreeSet::new());

        // Assert
        assert!(!document.html.contains("markdown-alert"));
        assert!(document.html.contains("<blockquote>"));
    }

    #[test]
    fn metadata_blocks_plus_and_minus_then_render_literally() {
        // Arrange
        let plus_markdown = "Body\n\n+++\ntitle = \"test\"\n+++\n\nMore";
        let minus_markdown = "Body\n\n---\ntitle: test\n---\n\nMore";

        // Act
        let plus_doc = render_test(plus_markdown, 0, "document.md", &BTreeSet::new());
        let minus_doc = render_test(minus_markdown, 0, "document.md", &BTreeSet::new());

        // Assert
        assert!(plus_doc.html.contains("+++"));
        assert!(plus_doc.html.contains("title = “test”"));
        assert!(!minus_doc.html.contains("document-metadata"));
        assert!(minus_doc.html.contains("title: test"));
        assert!(minus_doc.html.contains("<hr"));
    }

    #[test]
    fn defined_footnote_then_renders_reference_and_definition() {
        // Arrange
        let markdown = "Note reference[^1].\n\n[^1]: Note content.";

        // Act
        let document = render_test(markdown, 0, "document.md", &BTreeSet::new());

        // Assert
        assert!(document
            .html
            .contains("<sup class=\"footnote-reference\"><a href=\"#1\">1</a></sup>"));
        assert!(document
            .html
            .contains("<div class=\"footnote-definition\" id=\"1\"><sup class=\"footnote-definition-label\">1</sup>"));
        assert!(document.html.contains("<p>Note content.</p>"));
    }

    #[test]
    fn undefined_footnote_reference_then_renders_literal_text() {
        // Arrange
        let markdown = "Here is an [^undefined] reference.";

        // Act
        let document = render_test(markdown, 0, "document.md", &BTreeSet::new());

        // Assert
        assert!(!document.html.contains("<sup class=\"footnote-reference\">"));
        assert!(document
            .html
            .contains("<p>Here is an [^undefined] reference.</p>"));
    }

    #[test]
    fn consecutive_footnote_definitions_then_render_as_separate_items() {
        // Arrange
        let markdown = "Two notes[^a][^b].\n\n[^a]: First note\n[^b]: Second note";

        // Act
        let document = render_test(markdown, 0, "document.md", &BTreeSet::new());

        // Assert
        assert!(document
            .html
            .contains("<div class=\"footnote-definition\" id=\"a\">"));
        assert!(document
            .html
            .contains("<div class=\"footnote-definition\" id=\"b\">"));
        assert!(document.html.contains("<p>First note</p>"));
        assert!(document.html.contains("<p>Second note</p>"));
    }

    #[test]
    fn indented_footnote_continuation_then_stays_inside_footnote() {
        // Arrange
        let markdown = "A note[^1].\n\n[^1]: First paragraph.\n\n    Continuation paragraph.\n\nAfter footnote.";

        // Act
        let document = render_test(markdown, 0, "document.md", &BTreeSet::new());

        // Assert
        assert!(document.html.contains(
            "<div class=\"footnote-definition\" id=\"1\"><sup class=\"footnote-definition-label\">1</sup>\n<p>First paragraph.</p>\n<p>Continuation paragraph.</p>\n</div>"
        ));
        assert!(document.html.contains("<p>After footnote.</p>"));
    }

    #[test]
    fn heading_attribute_block_with_valid_id_and_classes_then_preserves_them() {
        // Arrange
        let markdown = "# Title {#intro .lead}";

        // Act
        let document = render_test(markdown, 0, "document.md", &BTreeSet::new());

        // Assert
        assert!(document
            .html
            .contains("<h1 id=\"intro\" class=\"lead\">Title</h1>"));
    }

    #[test]
    fn html_comment_with_math_then_renders_escaped_comment_text() {
        // Arrange
        let markdown = "<!-- $x$ -->";

        // Act
        let document = render_test(markdown, 0, "document.md", &BTreeSet::new());

        // Assert
        assert!(!document.html.contains("<!--"));
        assert!(document.html.contains("&lt;!-- $x$ --&gt;"));
    }

    #[test]
    fn strikethrough_tasklist_and_smart_quotes_then_render_as_before() {
        // Arrange
        let markdown = "~~strike~~\n\n- [ ] task\n\n\"quoted\"";

        // Act
        let document = render_test(markdown, 0, "document.md", &BTreeSet::new());

        // Assert
        assert!(document.html.contains("<del>strike</del>"));
        assert!(document.html.contains(r#"type="checkbox""#));
        assert!(document.html.contains("“quoted”"));
    }

    #[test]
    fn inline_math_with_underscores_then_emits_span_with_verbatim_tex() {
        // Arrange
        let markdown = "The frame takes $T_{\\text{frame}}$.";

        // Act
        let document = render_test(markdown, 0, "document.md", &BTreeSet::new());

        // Assert
        assert!(document
            .html
            .contains(r#"<span class="math-inline" data-math-inline>T_{\text{frame}}</span>"#));
        assert!(!document.html.contains("<em>"));
    }

    #[test]
    fn inline_math_with_asterisks_then_emits_no_emphasis() {
        // Arrange
        let markdown = "$a*b*c$ and $x_1_2$";

        // Act
        let document = render_test(markdown, 0, "document.md", &BTreeSet::new());

        // Assert
        assert!(document
            .html
            .contains(r#"<span class="math-inline" data-math-inline>a*b*c</span>"#));
        assert!(document
            .html
            .contains(r#"<span class="math-inline" data-math-inline>x_1_2</span>"#));
        assert!(!document.html.contains("<em>"));
        assert!(!document.html.contains("<strong>"));
    }

    #[test]
    fn display_math_multiline_then_emits_display_span_preserving_newlines() {
        // Arrange
        let markdown = "$$\n\\begin{aligned}\na &= b\n\\end{aligned}\n$$";

        // Act
        let document = render_test(markdown, 0, "document.md", &BTreeSet::new());

        // Assert
        assert!(document.html.contains(
            "<span class=\"math-display\" data-math-display>\n\\begin{aligned}\na &amp;= b\n\\end{aligned}\n</span>"
        ));
    }

    #[test]
    fn display_math_spanning_lines_then_keeps_line_breaks_in_span_text() {
        // Arrange
        let markdown = "$$\n\\begin{aligned}\na &= b\n\\end{aligned}\n$$";

        // Act
        let document = render_test(markdown, 0, "document.md", &BTreeSet::new());

        // Assert
        assert!(document.html.contains(
            "<span class=\"math-display\" data-math-display>\n\\begin{aligned}\na &amp;= b\n\\end{aligned}\n</span>"
        ));
    }

    #[test]
    fn math_in_heading_then_emits_span_inside_heading() {
        // Arrange
        let markdown = "# Chapter $1$: $x + y$";

        // Act
        let document = render_test(markdown, 0, "document.md", &BTreeSet::new());

        // Assert
        assert!(document.html.contains(
            r#"<h1>Chapter <span class="math-inline" data-math-inline>1</span>: <span class="math-inline" data-math-inline>x + y</span></h1>"#
        ));
    }

    #[test]
    fn math_in_blockquote_and_list_item_then_emits_spans_in_place() {
        // Arrange
        let markdown = "> $x$\n\n- $y$";

        // Act
        let document = render_test(markdown, 0, "document.md", &BTreeSet::new());

        // Assert
        assert!(document.html.contains(
            r#"<blockquote>
<p><span class="math-inline" data-math-inline>x</span></p>
</blockquote>"#
        ));
        assert!(document
            .html
            .contains(r#"<li><span class="math-inline" data-math-inline>y</span></li>"#));
    }

    #[test]
    fn math_in_heading_link_footnote_and_table_cell_then_emits_spans_in_place() {
        // Arrange
        let markdown = "# Heading $h$\n\n[$l$](https://example.com)\n\nNote[^1].\n\n[^1]: Footnote $f$\n\n| Col |\n| --- |\n| $c$ |";

        // Act
        let document = render_test(markdown, 0, "document.md", &BTreeSet::new());

        // Assert
        assert!(document
            .html
            .contains(r#"<h1>Heading <span class="math-inline" data-math-inline>h</span></h1>"#));
        assert!(document.html.contains(
            r#"<a href="https://example.com"><span class="math-inline" data-math-inline>l</span></a>"#
        ));
        assert!(document
            .html
            .contains(r#"Footnote <span class="math-inline" data-math-inline>f</span>"#));
        assert!(document
            .html
            .contains(r#"<td><span class="math-inline" data-math-inline>c</span></td>"#));
    }

    #[test]
    fn currency_range_without_escapes_then_renders_math_per_parser_rule() {
        // Arrange
        let markdown = "Range $5-$10";

        // Act
        let document = render_test(markdown, 0, "document.md", &BTreeSet::new());

        // Assert
        // D1: "5-" renders as math, followed by literal "10"
        assert!(document
            .html
            .contains(r#"Range <span class="math-inline" data-math-inline>5-</span>10"#));
    }

    #[test]
    fn digit_after_closing_dollar_then_renders_math_followed_by_digit() {
        // Arrange
        let markdown = "$y$2";

        // Act
        let document = render_test(markdown, 0, "document.md", &BTreeSet::new());

        // Assert
        // D2: "y" renders as math, followed by literal "2"
        assert!(document
            .html
            .contains(r#"<span class="math-inline" data-math-inline>y</span>2"#));
    }

    #[test]
    fn shell_expression_in_prose_then_renders_math_per_parser_rule() {
        // Arrange
        let markdown = "$(CC)$(FLAGS)";

        // Act
        let document = render_test(markdown, 0, "document.md", &BTreeSet::new());

        // Assert
        // D6: "(CC)" renders as math, followed by literal "(FLAGS)"
        assert!(document
            .html
            .contains(r#"<span class="math-inline" data-math-inline>(CC)</span>(FLAGS)"#));
    }

    #[test]
    fn math_tex_with_html_characters_then_escapes_span_text() {
        // Arrange
        let markdown = r#"$a<b \text{"q"}$"#;

        // Act
        let document = render_test(markdown, 0, "document.md", &BTreeSet::new());

        // Assert
        assert!(document.html.contains(
            r#"<span class="math-inline" data-math-inline>a&lt;b \text{&quot;q&quot;}</span>"#
        ));
    }

    #[test]
    fn display_math_in_table_cell_then_emits_display_span_inside_cell() {
        // Arrange
        let markdown = "| Col |\n| --- |\n| $$x$$ |";

        // Act
        let document = render_test(markdown, 0, "document.md", &BTreeSet::new());

        // Assert
        assert!(document
            .html
            .contains(r#"<td><span class="math-display" data-math-display>x</span></td>"#));
    }

    #[test]
    fn display_math_paragraph_then_contains_no_block_element_inside_paragraph() {
        // Arrange
        let markdown = "$$x$$";

        // Act
        let document = render_test(markdown, 0, "document.md", &BTreeSet::new());

        // Assert
        assert!(document
            .html
            .contains(r#"<p><span class="math-display" data-math-display>x</span></p>"#));
        assert!(!document.html.contains("<div"));
    }

    #[test]
    fn fenced_math_block_then_emits_math_block_container_with_escaped_source() {
        // Arrange
        let markdown = "```math\n\\frac{1}{2}\n```";

        // Act
        let document = render_test(markdown, 0, "document.md", &BTreeSet::new());

        // Assert
        assert!(document.html.contains(
            r#"<div class="math-block" data-math-block><div class="math-target"></div><p class="math-error" hidden>Formula rendering failed. The source is shown below.</p><details class="math-source"><summary>Formula source</summary><pre><code>\frac{1}{2}
</code></pre></details></div>"#
        ));
        assert!(!document.html.contains("language-math"));
    }

    #[test]
    fn fenced_math_block_with_mixed_case_info_then_emits_math_block_container() {
        // Arrange
        let markdown = "```Math\n\\sum x\n```";

        // Act
        let document = render_test(markdown, 0, "document.md", &BTreeSet::new());

        // Assert
        assert!(document.html.contains(
            r#"<div class="math-block" data-math-block><div class="math-target"></div><p class="math-error" hidden>Formula rendering failed. The source is shown below.</p><details class="math-source"><summary>Formula source</summary><pre><code>\sum x
</code></pre></details></div>"#
        ));
        assert!(!document.html.contains("language-Math"));
    }

    #[test]
    fn fenced_math_block_inside_list_item_and_blockquote_then_emits_container_inside() {
        // Arrange
        let markdown = "> ```math\n> x\n> ```\n\n- ```math\n  y\n  ```";

        // Act
        let document = render_test(markdown, 0, "document.md", &BTreeSet::new());

        // Assert
        assert!(document.html.contains(
            "<blockquote>\n<div class=\"math-block\" data-math-block><div class=\"math-target\"></div><p class=\"math-error\" hidden>Formula rendering failed. The source is shown below.</p><details class=\"math-source\"><summary>Formula source</summary><pre><code>x\n</code></pre></details></div></blockquote>"
        ));
        assert!(document.html.contains(
            "<li><div class=\"math-block\" data-math-block><div class=\"math-target\"></div><p class=\"math-error\" hidden>Formula rendering failed. The source is shown below.</p><details class=\"math-source\"><summary>Formula source</summary><pre><code>y\n</code></pre></details></div></li>"
        ));
    }

    #[test]
    fn fenced_math_source_with_script_tag_then_escapes_source() {
        // Arrange
        let markdown = "```math\n<script>alert(1)</script>\n```";

        // Act
        let document = render_test(markdown, 0, "document.md", &BTreeSet::new());

        // Assert
        assert!(!document.html.contains("<script>"));
        assert!(document
            .html
            .contains("&lt;script&gt;alert(1)&lt;/script&gt;"));
    }

    #[test]
    fn spaced_dollar_delimiters_then_render_literal_text() {
        // Arrange
        let markdown = "$ 100 and 200 $";

        // Act
        let document = render_test(markdown, 0, "document.md", &BTreeSet::new());

        // Assert
        assert_eq!(document.html, "<p>$ 100 and 200 $</p>\n");
        assert!(!document.html.contains("data-math"));
    }

    #[test]
    fn currency_amounts_then_render_literal_text() {
        // Arrange
        let markdown = "It costs $10 and $20.";

        // Act
        let document = render_test(markdown, 0, "document.md", &BTreeSet::new());

        // Assert
        assert_eq!(document.html, "<p>It costs $10 and $20.</p>\n");
        assert!(!document.html.contains("data-math"));
    }

    #[test]
    fn escaped_dollar_signs_then_render_literal_dollars() {
        // Arrange
        let markdown = r"\$50 and \$100";

        // Act
        let document = render_test(markdown, 0, "document.md", &BTreeSet::new());

        // Assert
        assert_eq!(document.html, "<p>$50 and $100</p>\n");
        assert!(!document.html.contains("data-math"));
    }

    #[test]
    fn code_span_with_dollars_then_preserves_code_without_math_span() {
        // Arrange
        let markdown = "`echo $PATH` and `$x$`";

        // Act
        let document = render_test(markdown, 0, "document.md", &BTreeSet::new());

        // Assert
        assert!(document
            .html
            .contains("<p><code>echo $PATH</code> and <code>$x$</code></p>"));
        assert!(!document.html.contains("data-math"));
    }

    #[test]
    fn code_span_and_code_block_with_dollar_math_then_emit_no_math_span() {
        // Arrange
        let markdown = "`$x$`\n\n```\n$y$\n```";

        // Act
        let document = render_test(markdown, 0, "document.md", &BTreeSet::new());

        // Assert
        assert!(document.html.contains("<code>$x$</code>"));
        assert!(document.html.contains("<pre><code>$y$\n</code></pre>"));
        assert!(!document.html.contains("data-math"));
    }

    #[test]
    fn nested_list_and_blockquote_fences_with_dollar_math_then_emit_no_math_span() {
        // Arrange
        let markdown = "> ```\n> $x$\n> ```\n\n- ```\n  $y$\n  ```";

        // Act
        let document = render_test(markdown, 0, "document.md", &BTreeSet::new());

        // Assert
        assert!(document.html.contains("<pre><code>$x$\n</code></pre>"));
        assert!(document.html.contains("<pre><code>$y$\n</code></pre>"));
        assert!(!document.html.contains("data-math"));
    }

    #[test]
    fn link_destination_and_autolink_with_dollars_then_preserve_urls() {
        // Arrange
        let markdown = "[l](https://a.example/$x$) and <https://a.example/$x$>";

        // Act
        let document = render_test(markdown, 0, "document.md", &BTreeSet::new());

        // Assert
        assert!(document
            .html
            .contains(r#"<a href="https://a.example/$x$">l</a>"#));
        assert!(document
            .html
            .contains(r#"<a href="https://a.example/$x$">https://a.example/$x$</a>"#));
        assert!(!document.html.contains("data-math"));
    }

    #[test]
    fn diagram_fences_with_dollar_math_then_preserve_source_without_math_span() {
        // Arrange
        let markdown = "```mermaid\ngraph TD\n  A[$a$] --> B\n```";

        // Act
        let document = render_test(markdown, 0, "document.md", &BTreeSet::new());

        // Assert
        assert!(document.html.contains("A[$a$] --&gt; B"));
        assert!(!document.html.contains("data-math"));
    }

    #[test]
    fn table_with_unescaped_pipe_in_math_then_splits_cell_per_parser_rule() {
        // Arrange
        let markdown = "| Parameter | Formula | Description |\n| :--- | :--- | :--- |\n| Normal | $|x|$ | Absolute value |";

        // Act
        let document = render_test(markdown, 0, "document.md", &BTreeSet::new());

        // Assert
        // D3: unescaped pipe inside $|x|$ splits the cell before math is parsed.
        // It produces separate cells for "$" and "x", dropping trailing content beyond column count.
        assert!(document.html.contains(
            "<td style=\"text-align: left\">$</td><td style=\"text-align: left\">x</td>"
        ));
        assert!(!document.html.contains("data-math-inline"));
    }

    #[test]
    fn table_with_escaped_pipe_in_math_then_preserves_cell_and_strips_escape() {
        // Arrange
        let markdown = "| Parameter | Formula | Description |\n| :--- | :--- | :--- |\n| Normal | $\\|x\\|$ | Absolute value |";

        // Act
        let document = render_test(markdown, 0, "document.md", &BTreeSet::new());

        // Assert
        // D3: escaped pipe keeps single cell, stripping backslash.
        assert!(document.html.contains(
            r#"<td style="text-align: left"><span class="math-inline" data-math-inline>|x|</span></td>"#
        ));
    }

    #[test]
    fn display_math_with_block_starter_then_terminates_paragraph() {
        // Arrange
        let markdown = "$$\n> quote\n$$";

        // Act
        let document = render_test(markdown, 0, "document.md", &BTreeSet::new());

        // Assert
        // D7: block starter line inside $$...$$ terminates paragraph; no display math
        assert!(!document.html.contains("data-math-display"));
        assert!(document.html.contains("<blockquote>"));
    }

    #[test]
    fn image_alt_with_inline_math_then_contains_literal_dollar_source() {
        // Arrange
        let markdown = "![speed $v$](plot.png)";

        // Act
        let document = render_test(markdown, 0, "document.md", &BTreeSet::new());

        // Assert
        assert!(document.html.contains(r#"alt="speed $v$""#));
        assert!(!document.html.contains("data-math-inline"));
    }

    #[test]
    fn image_alt_with_display_math_then_contains_literal_double_dollar_source() {
        // Arrange
        let markdown = "![area $$r^2$$](a.png)";

        // Act
        let document = render_test(markdown, 0, "document.md", &BTreeSet::new());

        // Assert
        assert!(document.html.contains(r#"alt="area $$r^2$$""#));
        assert!(!document.html.contains("data-math-display"));
    }

    #[test]
    fn image_alt_with_html_and_math_then_escapes_without_math_span() {
        // Arrange
        let markdown = "![a <b> $x$](i.png)";

        // Act
        let document = render_test(markdown, 0, "document.md", &BTreeSet::new());

        // Assert
        assert!(document.html.contains(r#"alt="a &lt;b&gt; $x$""#));
        assert!(!document.html.contains("data-math-inline"));
    }

    #[test]
    fn fenced_math_extra_block_then_remains_code_block() {
        // Arrange
        let markdown = "```math extra\nfoo\n```";

        // Act
        let document = render_test(markdown, 0, "document.md", &BTreeSet::new());

        // Assert
        assert!(document
            .html
            .contains("<pre><code class=\"language-math\">foo\n</code></pre>"));
        assert!(!document.html.contains("data-math-block"));
    }

    #[test]
    fn review_markdown_relative_links_then_rewrite_with_snapshot_id_before_fragment() {
        let markdown = concat!(
            "[Doc](other.md#sec-1) ",
            "[Diagram](../diagrams/arch.puml#top) ",
            "[Code](../src/lib.rs#L10-L20)"
        );
        let authorized = BTreeSet::from([
            "docs/other.md".to_owned(),
            "diagrams/arch.puml".to_owned(),
            "src/lib.rs".to_owned(),
        ]);

        let document = render_review_markdown(
            markdown,
            "docs/spec.md",
            7,
            "/review/diagrams/7",
            |idx| format!("key-{idx}"),
            |path| authorized.contains(path),
        );

        assert!(document
            .html
            .contains(r#"href="/review/view/docs/other.md?snapshot_id=7#sec-1""#));
        assert!(document
            .html
            .contains(r#"href="/review/view/diagrams/arch.puml?snapshot_id=7#top""#));
        assert!(document
            .html
            .contains(r#"href="/review/view/src/lib.rs?snapshot_id=7#L10-L20""#));
    }

    #[test]
    fn review_markdown_authored_query_parameters_then_strip_while_preserving_fragment() {
        let markdown = concat!(
            "[Token](other.md?token=fake#sec-1) ",
            "[Format](other.md?format=json#sec-2) ",
            "[Snapshot](other.md?snapshot_id=99&extra=1#sec-3) ",
            "[Plain](other.md?snapshot_id=99)"
        );

        let document = render_review_markdown(
            markdown,
            "docs/spec.md",
            3,
            "/review/diagrams/3",
            |idx| format!("key-{idx}"),
            |path| path == "docs/other.md",
        );

        assert!(document
            .html
            .contains(r#"href="/review/view/docs/other.md?snapshot_id=3#sec-1""#));
        assert!(document
            .html
            .contains(r#"href="/review/view/docs/other.md?snapshot_id=3#sec-2""#));
        assert!(document
            .html
            .contains(r#"href="/review/view/docs/other.md?snapshot_id=3#sec-3""#));
        assert!(document
            .html
            .contains(r#"href="/review/view/docs/other.md?snapshot_id=3""#));
        assert!(!document.html.contains("token=fake"));
        assert!(!document.html.contains("format=json"));
        assert!(!document.html.contains("snapshot_id=99"));
        assert!(!document.html.contains("extra=1"));
    }

    #[test]
    fn review_markdown_authorized_dotfile_link_then_rewrites_to_review_view() {
        let markdown = "[Workflow](../.github/workflows/ci.yml#L12)";

        let document = render_review_markdown(
            markdown,
            "docs/spec.md",
            4,
            "/review/diagrams/4",
            |idx| format!("key-{idx}"),
            |path| path == ".github/workflows/ci.yml",
        );

        assert!(document
            .html
            .contains(r#"href="/review/view/.github/workflows/ci.yml?snapshot_id=4#L12""#));
    }

    #[test]
    fn review_markdown_unauthorized_external_and_invalid_source_links_then_stay_unrewritten() {
        let markdown = concat!(
            "[Secret](../secret.rs) ",
            "[External](https://example.com/docs/a.md) ",
            "[BadLine](../src/lib.rs#Lx) ",
            "[Reversed](../src/lib.rs#L60-L42) ",
            "[Zero](../src/lib.rs#L0)"
        );

        let document = render_review_markdown(
            markdown,
            "docs/spec.md",
            5,
            "/review/diagrams/5",
            |idx| format!("key-{idx}"),
            |path| path == "src/lib.rs",
        );

        assert!(document.html.contains(r#"href="../secret.rs""#));
        assert!(document
            .html
            .contains(r#"href="https://example.com/docs/a.md""#));
        assert!(document.html.contains(r#"href="../src/lib.rs#Lx""#));
        assert!(document.html.contains(r#"href="../src/lib.rs#L60-L42""#));
        assert!(document.html.contains(r#"href="../src/lib.rs#L0""#));
        assert!(!document.html.contains("/review/view/"));
    }

    #[test]
    fn review_markdown_plantuml_block_then_uses_configured_prefix_and_diagram_key() {
        let markdown = concat!(
            "```plantuml\n@startuml\nA -> B\n@enduml\n```\n\n",
            "```plantuml\n@startuml\nB -> C\n@enduml\n```"
        );

        let document = render_review_markdown(
            markdown,
            "docs/spec.md",
            9,
            "/review/diagrams/9/",
            |idx| format!("hash-{idx}"),
            |_| false,
        );

        assert_eq!(document.diagrams.len(), 2);
        assert!(document.html.contains(r#"src="/review/diagrams/9/hash-0""#));
        assert!(document.html.contains(r#"src="/review/diagrams/9/hash-1""#));
    }

    #[test]
    fn review_standalone_plantuml_then_uses_configured_prefix_and_diagram_key() {
        let source = "@startuml\nAlice -> Bob\n@enduml";

        let document = render_review_standalone_plantuml("/review/diagrams/12/", "abc123", source);

        assert_eq!(document.diagrams.len(), 1);
        assert_eq!(document.diagrams[0].source, source);
        assert!(document
            .html
            .contains(r#"src="/review/diagrams/12/abc123""#));
    }

    #[test]
    fn split_frontmatter_body_then_aligns_closed_missing_and_unclosed_boundaries() {
        let closed = "---\ntitle: Spec\n---\n# Heading\n";
        let (fm, body) = super::split_frontmatter_body(closed);
        assert_eq!(fm, "---\ntitle: Spec\n---\n");
        assert_eq!(body, "# Heading\n");

        let plain = "# Heading\nBody\n";
        let (fm_plain, body_plain) = super::split_frontmatter_body(plain);
        assert_eq!(fm_plain, "");
        assert_eq!(body_plain, plain);

        let unclosed = "---\ntitle: Broken\n# Heading\n";
        let (fm_unclosed, body_unclosed) = super::split_frontmatter_body(unclosed);
        assert_eq!(fm_unclosed, "");
        assert_eq!(body_unclosed, unclosed);
    }

    #[test]
    fn review_markdown_with_sections_then_preserves_cross_section_references_and_footnotes() {
        let markdown = concat!(
            "---\ntitle: Spec\n---\n\nIntro\n\n",
            "# First\n\nSee [Guide][guide] and note[^1].\n\n",
            "> ## Quoted\n\n",
            "```bash\n# comment\n```\n\n",
            "Second\n------\n\n[guide]: other.md\n\n[^1]: Cross-section note.\n"
        );
        let headings = [
            super::SectionWrapper {
                key_id: r#"[["First"],0]"#,
                state: "reviewed",
                level: 1,
            },
            super::SectionWrapper {
                key_id: r#"[["First","Second"],0]"#,
                state: "updated",
                level: 2,
            },
        ];
        let document = super::render_review_markdown_with_sections(
            markdown,
            "docs/spec.md",
            5,
            "/review/diagrams/5",
            |idx| format!("d-{idx}"),
            |path| path == "docs/other.md",
            Some(super::SectionWrapper {
                key_id: "[[],0]",
                state: "unreviewed",
                level: 0,
            }),
            &headings,
        );
        assert!(document.html.contains(
            r#"<section class="review-section" data-section-key="[[],0]" data-section-state="unreviewed" data-heading-level="0">"#
        ));
        assert!(document.html.contains(
            r#"<section class="review-section" data-section-key="[[&quot;First&quot;],0]" data-section-state="reviewed" data-heading-level="1">"#
        ));
        assert!(document.html.contains(
            r#"<section class="review-section" data-section-key="[[&quot;First&quot;,&quot;Second&quot;],0]" data-section-state="updated" data-heading-level="2">"#
        ));
        assert!(document
            .html
            .contains(r#"href="/review/view/docs/other.md?snapshot_id=5""#));
        assert!(document.html.contains("Cross-section note."));
        assert_eq!(
            document
                .html
                .matches(r#"<section class="review-section""#)
                .count(),
            3
        );
        assert_eq!(document.html.matches("</section>").count(), 4);
    }

    #[test]
    fn review_markdown_with_sections_then_does_not_split_heading_inside_footnote_definition() {
        let markdown = concat!(
            "# Top\n\n",
            "Body with footnote[^1].\n\n",
            "[^1]:\n\n    ## Note\n\n    Footnote body.\n\n",
            "## Next\n\nDone.\n"
        );
        let headings = [
            super::SectionWrapper {
                key_id: r#"[["Top"],0]"#,
                state: "unreviewed",
                level: 1,
            },
            super::SectionWrapper {
                key_id: r#"[["Top","Next"],0]"#,
                state: "reviewed",
                level: 2,
            },
        ];
        let document = super::render_review_markdown_with_sections(
            markdown,
            "docs/spec.md",
            1,
            "/review/diagrams/1",
            |idx| format!("d-{idx}"),
            |_| false,
            None,
            &headings,
        );
        assert_eq!(
            document
                .html
                .matches(r#"<section class="review-section""#)
                .count(),
            2
        );
        assert!(document.html.contains(
            r#"<section class="review-section" data-section-key="[[&quot;Top&quot;,&quot;Next&quot;],0]" data-section-state="reviewed" data-heading-level="2">"#
        ));
        assert!(document.html.contains("<h2>Note</h2>"));
        let note_pos = document.html.find("<h2>Note</h2>").unwrap();
        let next_section_pos = document
            .html
            .find(r#"data-section-key="[[&quot;Top&quot;,&quot;Next&quot;],0]""#)
            .unwrap();
        assert!(note_pos < next_section_pos);
    }

    fn temporary_source_link_root(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "lens-markdown-source-link-{}-{name}",
            std::process::id()
        ))
    }
}
