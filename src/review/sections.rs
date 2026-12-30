use std::{
    collections::{BTreeMap, HashMap},
    ops::Range,
    path::Path,
};

use pulldown_cmark::{Event, HeadingLevel, Parser, Tag, TagEnd};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::types::{SectionKey, MAX_SNIPPET_CHARS};
use crate::{
    markdown::{
        escape_html, is_section_container_end, is_section_container_start, is_valid_source_suffix,
        render_markdown_with_hooks, split_frontmatter_body, split_link_suffix, RenderedDocument,
        LENS_OPTIONS,
    },
    source_link::{encode_route_path, normalize_relative_link},
};

#[derive(Clone, Debug)]
pub(crate) struct SectionWrapper<'a> {
    pub(crate) key_id: &'a str,
    pub(crate) state: &'a str,
    pub(crate) level: u8,
}

fn section_open_html(wrapper: &SectionWrapper<'_>) -> String {
    format!(
        r#"<section class="review-section" data-section-key="{}" data-section-state="{}" data-heading-level="{}">"#,
        escape_html(wrapper.key_id),
        escape_html(wrapper.state),
        wrapper.level,
    )
}

fn with_snapshot_query(suffix: &str, snapshot_id: u64) -> String {
    let fragment = suffix.find('#').map_or("", |pos| &suffix[pos..]);
    format!("?snapshot_id={snapshot_id}{fragment}")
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

pub(crate) struct ReviewMarkdownRender<'a> {
    pub(crate) markdown: &'a str,
    pub(crate) current_path: &'a str,
    pub(crate) snapshot_id: u64,
    pub(crate) diagram_url_prefix: &'a str,
    pub(crate) preamble: Option<SectionWrapper<'a>>,
    pub(crate) headings: &'a [SectionWrapper<'a>],
}

pub(crate) fn render_review_markdown_with_sections(
    input: ReviewMarkdownRender<'_>,
    diagram_key_for: impl Fn(usize) -> String,
    is_authorized_link: impl Fn(&str) -> bool,
) -> RenderedDocument {
    let preamble_wrapper = input
        .preamble
        .as_ref()
        .map(|wrapper| (section_open_html(wrapper), "</section>"));
    let headings = input.headings;
    render_markdown_with_hooks(
        input.markdown,
        diagram_key_for,
        input.diagram_url_prefix,
        |destination| {
            resolve_review_link(
                destination,
                input.current_path,
                input.snapshot_id,
                &is_authorized_link,
            )
        },
        preamble_wrapper,
        |index| {
            headings
                .get(index)
                .map(|wrapper| (section_open_html(wrapper), "</section>"))
        },
    )
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct MarkdownSection {
    pub(crate) key: SectionKey,
    pub(crate) key_id: String,
    pub(crate) title: String,
    pub(crate) level: u8,
    pub(crate) hash: String,
    pub(crate) snippet: String,
    pub(crate) byte_range: Range<usize>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SectionReviewStatus {
    Unreviewed,
    Reviewed,
    Updated,
}

impl SectionReviewStatus {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Unreviewed => "unreviewed",
            Self::Reviewed => "reviewed",
            Self::Updated => "updated",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub(crate) struct EvaluatedSection {
    pub(crate) key_id: String,
    pub(crate) heading_path: Vec<String>,
    pub(crate) occurrence: usize,
    pub(crate) title: String,
    pub(crate) level: u8,
    pub(crate) status: SectionReviewStatus,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
pub(crate) struct SectionCounts {
    pub(crate) total: usize,
    pub(crate) reviewed: usize,
    pub(crate) updated: usize,
    pub(crate) unreviewed: usize,
}

struct PendingHeading {
    start: usize,
    level: u8,
    title: String,
}

fn heading_level_u8(level: HeadingLevel) -> u8 {
    match level {
        HeadingLevel::H1 => 1,
        HeadingLevel::H2 => 2,
        HeadingLevel::H3 => 3,
        HeadingLevel::H4 => 4,
        HeadingLevel::H5 => 5,
        HeadingLevel::H6 => 6,
    }
}

fn normalize_section_text(text: &str) -> String {
    let lf = text.replace("\r\n", "\n");
    lf.split('\n')
        .map(|line| line.trim_end_matches([' ', '\t']))
        .collect::<Vec<_>>()
        .join("\n")
}

fn hash_normalized_section(text: &str) -> String {
    let normalized = normalize_section_text(text);
    let mut hasher = Sha256::new();
    hasher.update(normalized.as_bytes());
    format!("{:x}", hasher.finalize())
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    text.chars().take(max_chars).collect()
}

fn build_section_snippet(raw_text: &str) -> String {
    let normalized = normalize_section_text(raw_text);
    truncate_chars(normalized.trim(), MAX_SNIPPET_CHARS)
}

fn collect_top_level_headings(body: &str) -> Vec<(usize, u8, String)> {
    let parser = Parser::new_ext(body, LENS_OPTIONS).into_offset_iter();
    let mut container_depth: usize = 0;
    let mut active_heading: Option<PendingHeading> = None;
    let mut headings: Vec<(usize, u8, String)> = Vec::new();

    for (event, range) in parser {
        match event {
            Event::Start(ref tag) if is_section_container_start(tag) => {
                container_depth += 1;
            }
            Event::End(ref tag_end) if is_section_container_end(tag_end) => {
                container_depth = container_depth.saturating_sub(1);
            }
            Event::Start(Tag::Heading { level, .. }) if container_depth == 0 => {
                active_heading = Some(PendingHeading {
                    start: range.start,
                    level: heading_level_u8(level),
                    title: String::new(),
                });
            }
            Event::End(TagEnd::Heading(_)) => {
                if let Some(heading) = active_heading.take() {
                    headings.push((
                        heading.start,
                        heading.level,
                        heading.title.trim().to_owned(),
                    ));
                }
            }
            Event::Text(text)
            | Event::Code(text)
            | Event::InlineMath(text)
            | Event::DisplayMath(text) => {
                if let Some(heading) = active_heading.as_mut() {
                    heading.title.push_str(&text);
                }
            }
            Event::SoftBreak | Event::HardBreak => {
                if let Some(heading) = active_heading.as_mut() {
                    heading.title.push(' ');
                }
            }
            _ => {}
        }
    }
    headings
}

fn build_preamble_section(
    frontmatter_raw: &str,
    leading_body: &str,
    byte_range: Range<usize>,
) -> Option<MarkdownSection> {
    if frontmatter_raw.trim().is_empty() && leading_body.trim().is_empty() {
        return None;
    }
    let key = SectionKey::preamble();
    let (hash, snippet) = if frontmatter_raw.is_empty() {
        (
            hash_normalized_section(leading_body),
            build_section_snippet(leading_body),
        )
    } else {
        let mut combined = String::with_capacity(frontmatter_raw.len() + leading_body.len());
        combined.push_str(frontmatter_raw);
        combined.push_str(leading_body);
        (
            hash_normalized_section(&combined),
            build_section_snippet(&combined),
        )
    };
    Some(MarkdownSection {
        key_id: key.section_key_id(),
        key,
        title: "Preamble".to_owned(),
        level: 0,
        hash,
        snippet,
        byte_range,
    })
}

fn build_heading_sections(
    body: &str,
    frontmatter_len: usize,
    headings: &[(usize, u8, String)],
) -> Vec<MarkdownSection> {
    let mut path_stack: Vec<(u8, String)> = Vec::new();
    let mut occurrences: HashMap<Vec<String>, usize> = HashMap::new();
    let mut sections = Vec::with_capacity(headings.len());

    for (index, (start, level, title)) in headings.iter().enumerate() {
        let end = headings.get(index + 1).map(|h| h.0).unwrap_or(body.len());
        while path_stack
            .last()
            .is_some_and(|(stack_level, _)| *stack_level >= *level)
        {
            path_stack.pop();
        }
        path_stack.push((*level, title.clone()));
        let heading_path: Vec<String> = path_stack.iter().map(|(_, text)| text.clone()).collect();
        let counter = occurrences.entry(heading_path.clone()).or_insert(0);
        let occurrence = *counter;
        *counter += 1;
        let key = SectionKey {
            heading_path,
            occurrence,
        };
        sections.push(MarkdownSection {
            key_id: key.section_key_id(),
            key,
            title: title.clone(),
            level: *level,
            hash: hash_normalized_section(&body[*start..end]),
            snippet: build_section_snippet(&body[*start..end]),
            byte_range: (frontmatter_len + start)..(frontmatter_len + end),
        });
    }
    sections
}

pub(crate) fn partition_markdown_sections(markdown: &str) -> Vec<MarkdownSection> {
    let (frontmatter_raw, body) = split_frontmatter_body(markdown);
    let headings = collect_top_level_headings(body);
    let first_heading_start = headings.first().map(|h| h.0).unwrap_or(body.len());
    let frontmatter_len = frontmatter_raw.len();
    let mut sections = Vec::new();
    if let Some(preamble) = build_preamble_section(
        frontmatter_raw,
        &body[..first_heading_start],
        0..(frontmatter_len + first_heading_start),
    ) {
        sections.push(preamble);
    }
    sections.extend(build_heading_sections(body, frontmatter_len, &headings));
    sections
}

pub(crate) fn evaluate_section_statuses(
    sections: &[MarkdownSection],
    reviewed: Option<&BTreeMap<String, String>>,
) -> Vec<EvaluatedSection> {
    sections
        .iter()
        .map(|section| {
            let status = match reviewed.and_then(|map| map.get(&section.key_id)) {
                None => SectionReviewStatus::Unreviewed,
                Some(saved_hash) if saved_hash == &section.hash => SectionReviewStatus::Reviewed,
                Some(_) => SectionReviewStatus::Updated,
            };
            EvaluatedSection {
                key_id: section.key_id.clone(),
                heading_path: section.key.heading_path.clone(),
                occurrence: section.key.occurrence,
                title: section.title.clone(),
                level: section.level,
                status,
            }
        })
        .collect()
}

pub(crate) fn compute_section_counts(evaluated: &[EvaluatedSection]) -> SectionCounts {
    let mut counts = SectionCounts {
        total: evaluated.len(),
        ..SectionCounts::default()
    };
    for section in evaluated {
        match section.status {
            SectionReviewStatus::Unreviewed => counts.unreviewed += 1,
            SectionReviewStatus::Reviewed => counts.reviewed += 1,
            SectionReviewStatus::Updated => counts.updated += 1,
        }
    }
    counts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_or_whitespace_document_then_yields_no_sections() {
        assert!(partition_markdown_sections("").is_empty());
        assert!(partition_markdown_sections("   \n\t\r\n  ").is_empty());
    }

    #[test]
    fn preamble_with_frontmatter_or_leading_text_then_emits_preamble_before_first_heading() {
        let with_fm = "---\ntitle: Spec\n---\n\nIntro line.\n\n# Alpha\nBody A.\n";
        let sections = partition_markdown_sections(with_fm);
        assert_eq!(sections.len(), 2);
        assert_eq!(sections[0].key, SectionKey::preamble());
        assert_eq!(sections[0].key_id, "[[],0]");
        assert_eq!(sections[0].level, 0);
        assert_eq!(sections[0].title, "Preamble");
        assert_eq!(sections[1].key.heading_path, vec!["Alpha"]);

        let fm_changed = "---\ntitle: Updated\n---\n\nIntro line.\n\n# Alpha\nBody A.\n";
        let changed_sections = partition_markdown_sections(fm_changed);
        assert_ne!(sections[0].hash, changed_sections[0].hash);
        assert_eq!(sections[1].hash, changed_sections[1].hash);

        let no_preamble = "\n\n# Alpha\nBody A.\n";
        let without = partition_markdown_sections(no_preamble);
        assert_eq!(without.len(), 1);
        assert_eq!(without[0].level, 1);

        let leading_only = "Just a paragraph without headings.\n";
        let only_preamble = partition_markdown_sections(leading_only);
        assert_eq!(only_preamble.len(), 1);
        assert_eq!(only_preamble[0].key, SectionKey::preamble());
    }

    #[test]
    fn hashes_in_fenced_and_indented_code_blocks_then_do_not_split_sections() {
        let markdown = concat!(
            "# Real Heading\n\n",
            "```bash\n# not a heading\n## also not a heading\n```\n\n",
            "    # indented code comment\n\n",
            "## Second Heading\nDone.\n"
        );
        let sections = partition_markdown_sections(markdown);
        assert_eq!(sections.len(), 2);
        assert_eq!(sections[0].title, "Real Heading");
        assert_eq!(sections[1].title, "Second Heading");
        assert_eq!(
            sections[1].key.heading_path,
            vec!["Real Heading", "Second Heading"]
        );
    }

    #[test]
    fn setext_headings_then_partition_sections_with_correct_levels() {
        let markdown = "Title One\n=========\nBody one.\n\nSubtitle Two\n------------\nBody two.\n";
        let sections = partition_markdown_sections(markdown);
        assert_eq!(sections.len(), 2);
        assert_eq!(
            (sections[0].level, sections[0].title.as_str()),
            (1, "Title One")
        );
        assert_eq!(
            (sections[1].level, sections[1].title.as_str()),
            (2, "Subtitle Two")
        );
        assert_eq!(
            sections[1].key.heading_path,
            vec!["Title One", "Subtitle Two"]
        );
    }

    #[test]
    fn headings_nested_in_blockquotes_and_lists_then_do_not_split_sections() {
        let markdown = concat!(
            "# Top\n\n",
            "> ## Quoted Heading\n> Quoted text\n\n",
            "- Item one\n\n  ## List Heading\n\n  Item body\n\n",
            "## Next Top\nEnd.\n"
        );
        let sections = partition_markdown_sections(markdown);
        assert_eq!(sections.len(), 2);
        assert_eq!(sections[0].title, "Top");
        assert_eq!(sections[1].title, "Next Top");
    }

    #[test]
    fn heading_nested_in_footnote_definition_then_does_not_split_sections() {
        let markdown = concat!(
            "# Top\n\n",
            "Text[^1].\n\n",
            "[^1]:\n\n    ## Note\n\n    Footnote text.\n\n",
            "## Next Top\nEnd.\n"
        );
        let sections = partition_markdown_sections(markdown);
        assert_eq!(sections.len(), 2);
        assert_eq!(sections[0].title, "Top");
        assert_eq!(sections[1].title, "Next Top");
        assert_eq!(sections[1].key.heading_path, vec!["Top", "Next Top"]);
    }

    #[test]
    fn duplicate_sibling_and_cousin_headings_then_keep_distinct_paths_and_occurrences() {
        let markdown = concat!(
            "# Rule 1\n## Examples\nFirst.\n## Examples\nSecond.\n",
            "# Rule 2\n## Examples\nThird.\n"
        );
        let sections = partition_markdown_sections(markdown);
        let keys: Vec<(Vec<String>, usize)> = sections
            .iter()
            .map(|s| (s.key.heading_path.clone(), s.key.occurrence))
            .collect();
        assert_eq!(
            keys,
            vec![
                (vec!["Rule 1".into()], 0),
                (vec!["Rule 1".into(), "Examples".into()], 0),
                (vec!["Rule 1".into(), "Examples".into()], 1),
                (vec!["Rule 2".into()], 0),
                (vec!["Rule 2".into(), "Examples".into()], 0),
            ]
        );
    }

    #[test]
    fn crlf_and_trailing_horizontal_whitespace_then_produce_identical_section_hashes() {
        let lf = "# Alpha\nLine one.\nLine two.\n";
        let crlf_padded = "# Alpha   \r\nLine one.\t \r\nLine two.  \r\n";
        let s1 = partition_markdown_sections(lf);
        let s2 = partition_markdown_sections(crlf_padded);
        assert_eq!(s1[0].hash, s2[0].hash);

        let content_changed = "# Alpha\nLine one.\nLine TWO.\n";
        let s3 = partition_markdown_sections(content_changed);
        assert_ne!(s1[0].hash, s3[0].hash);
    }

    #[test]
    fn evaluate_section_statuses_and_counts_then_classify_unreviewed_reviewed_and_updated() {
        let v1 = partition_markdown_sections("# One\nA\n# Two\nB\n# Three\nC\n");
        let reviewed = BTreeMap::from([
            (v1[0].key_id.clone(), v1[0].hash.clone()),
            (v1[1].key_id.clone(), v1[1].hash.clone()),
        ]);
        let v2 = partition_markdown_sections("# One\nA\n# Two\nB modified\n# Three\nC\n");
        let evaluated = evaluate_section_statuses(&v2, Some(&reviewed));
        assert_eq!(evaluated[0].status, SectionReviewStatus::Reviewed);
        assert_eq!(evaluated[1].status, SectionReviewStatus::Updated);
        assert_eq!(evaluated[2].status, SectionReviewStatus::Unreviewed);
        assert_eq!(
            compute_section_counts(&evaluated),
            SectionCounts {
                total: 3,
                reviewed: 1,
                updated: 1,
                unreviewed: 1,
            }
        );
    }

    fn render_review_links(md: &str, snap_id: u64, allowed: &[&str]) -> String {
        let prefix = format!("/review/diagrams/{snap_id}");
        render_review_markdown_with_sections(
            ReviewMarkdownRender {
                markdown: md,
                current_path: "docs/spec.md",
                snapshot_id: snap_id,
                diagram_url_prefix: &prefix,
                preamble: None,
                headings: &[],
            },
            |idx| format!("key-{idx}"),
            |path| allowed.contains(&path),
        )
        .html
    }

    #[test]
    fn review_markdown_relative_links_then_rewrite_with_snapshot_id_before_fragment() {
        let markdown = concat!(
            "[Doc](other.md#sec-1) ",
            "[Diagram](../diagrams/arch.puml#top) ",
            "[Code](../src/lib.rs#L10-L20)"
        );

        let html = render_review_links(
            markdown,
            7,
            &["docs/other.md", "diagrams/arch.puml", "src/lib.rs"],
        );

        assert!(html.contains(r#"href="/review/view/docs/other.md?snapshot_id=7#sec-1""#));
        assert!(html.contains(r#"href="/review/view/diagrams/arch.puml?snapshot_id=7#top""#));
        assert!(html.contains(r#"href="/review/view/src/lib.rs?snapshot_id=7#L10-L20""#));
    }

    #[test]
    fn review_markdown_authored_query_parameters_then_strip_while_preserving_fragment() {
        let markdown = concat!(
            "[Token](other.md?token=fake#sec-1) ",
            "[Format](other.md?format=json#sec-2) ",
            "[Snapshot](other.md?snapshot_id=99&extra=1#sec-3) ",
            "[Plain](other.md?snapshot_id=99)"
        );

        let html = render_review_links(markdown, 3, &["docs/other.md"]);

        assert!(html.contains(r#"href="/review/view/docs/other.md?snapshot_id=3#sec-1""#));
        assert!(html.contains(r#"href="/review/view/docs/other.md?snapshot_id=3#sec-2""#));
        assert!(html.contains(r#"href="/review/view/docs/other.md?snapshot_id=3#sec-3""#));
        assert!(html.contains(r#"href="/review/view/docs/other.md?snapshot_id=3""#));
        assert!(!html.contains("token=fake"));
        assert!(!html.contains("format=json"));
        assert!(!html.contains("snapshot_id=99"));
        assert!(!html.contains("extra=1"));
    }

    #[test]
    fn review_markdown_authorized_dotfile_link_then_rewrites_to_review_view() {
        let html = render_review_links(
            "[Workflow](../.github/workflows/ci.yml#L12)",
            4,
            &[".github/workflows/ci.yml"],
        );

        assert!(html.contains(r#"href="/review/view/.github/workflows/ci.yml?snapshot_id=4#L12""#));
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

        let html = render_review_links(markdown, 5, &["src/lib.rs"]);

        assert!(html.contains(r#"href="../secret.rs""#));
        assert!(html.contains(r#"href="https://example.com/docs/a.md""#));
        assert!(html.contains(r#"href="../src/lib.rs#Lx""#));
        assert!(html.contains(r#"href="../src/lib.rs#L60-L42""#));
        assert!(html.contains(r#"href="../src/lib.rs#L0""#));
        assert!(!html.contains("/review/view/"));
    }

    #[test]
    fn review_markdown_plantuml_block_then_uses_configured_prefix_and_diagram_key() {
        let markdown = concat!(
            "```plantuml\n@startuml\nA -> B\n@enduml\n```\n\n",
            "```plantuml\n@startuml\nB -> C\n@enduml\n```"
        );

        let document = render_review_markdown_with_sections(
            ReviewMarkdownRender {
                markdown,
                current_path: "docs/spec.md",
                snapshot_id: 9,
                diagram_url_prefix: "/review/diagrams/9/",
                preamble: None,
                headings: &[],
            },
            |idx| format!("hash-{idx}"),
            |_| false,
        );

        assert_eq!(document.diagrams.len(), 2);
        assert!(document.html.contains(r#"src="/review/diagrams/9/hash-0""#));
        assert!(document.html.contains(r#"src="/review/diagrams/9/hash-1""#));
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
            SectionWrapper {
                key_id: r#"[["First"],0]"#,
                state: "reviewed",
                level: 1,
            },
            SectionWrapper {
                key_id: r#"[["First","Second"],0]"#,
                state: "updated",
                level: 2,
            },
        ];
        let document = render_review_markdown_with_sections(
            ReviewMarkdownRender {
                markdown,
                current_path: "docs/spec.md",
                snapshot_id: 5,
                diagram_url_prefix: "/review/diagrams/5",
                preamble: Some(SectionWrapper {
                    key_id: "[[],0]",
                    state: "unreviewed",
                    level: 0,
                }),
                headings: &headings,
            },
            |idx| format!("d-{idx}"),
            |path| path == "docs/other.md",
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
            SectionWrapper {
                key_id: r#"[["Top"],0]"#,
                state: "unreviewed",
                level: 1,
            },
            SectionWrapper {
                key_id: r#"[["Top","Next"],0]"#,
                state: "reviewed",
                level: 2,
            },
        ];
        let document = render_review_markdown_with_sections(
            ReviewMarkdownRender {
                markdown,
                current_path: "docs/spec.md",
                snapshot_id: 1,
                diagram_url_prefix: "/review/diagrams/1",
                preamble: None,
                headings: &headings,
            },
            |idx| format!("d-{idx}"),
            |_| false,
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
        assert!(document.html.contains(r#"<h2 id="note">Note</h2>"#));
        let note_pos = document.html.find(r#"<h2 id="note">Note</h2>"#).unwrap();
        let next_section_pos = document
            .html
            .find(r#"data-section-key="[[&quot;Top&quot;,&quot;Next&quot;],0]""#)
            .unwrap();
        assert!(note_pos < next_section_pos);
    }

    #[test]
    fn partition_markdown_sections_then_records_exact_full_document_byte_ranges() {
        let markdown =
            "---\ntitle: Spec\n---\n\nIntro.\n\n# First\nBody one.\n## Child\nBody two.\n";
        let sections = partition_markdown_sections(markdown);
        assert_eq!(sections.len(), 3);
        assert_eq!(
            &markdown[sections[0].byte_range.clone()],
            "---\ntitle: Spec\n---\n\nIntro.\n\n"
        );
        assert_eq!(
            &markdown[sections[1].byte_range.clone()],
            "# First\nBody one.\n"
        );
        assert_eq!(
            &markdown[sections[2].byte_range.clone()],
            "## Child\nBody two.\n"
        );
    }
}
