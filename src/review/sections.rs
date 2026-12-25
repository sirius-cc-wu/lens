use std::collections::{BTreeMap, HashMap};

use pulldown_cmark::{Event, HeadingLevel, Parser, Tag, TagEnd};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::types::{SectionKey, MAX_SNIPPET_CHARS};
use crate::markdown::{
    is_section_container_end, is_section_container_start, split_frontmatter_body, LENS_OPTIONS,
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct MarkdownSection {
    pub(crate) key: SectionKey,
    pub(crate) key_id: String,
    pub(crate) title: String,
    pub(crate) level: u8,
    pub(crate) hash: String,
    pub(crate) snippet: String,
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

pub(crate) fn normalize_section_text(text: &str) -> String {
    let lf = text.replace("\r\n", "\n");
    lf.split('\n')
        .map(|line| line.trim_end_matches([' ', '\t']))
        .collect::<Vec<_>>()
        .join("\n")
}

pub(crate) fn hash_normalized_section(text: &str) -> String {
    let normalized = normalize_section_text(text);
    let mut hasher = Sha256::new();
    hasher.update(normalized.as_bytes());
    format!("{:x}", hasher.finalize())
}

pub(crate) fn truncate_chars(text: &str, max_chars: usize) -> String {
    text.chars().take(max_chars).collect()
}

pub(crate) fn build_section_snippet(raw_text: &str) -> String {
    let normalized = normalize_section_text(raw_text);
    truncate_chars(normalized.trim(), MAX_SNIPPET_CHARS)
}

pub(crate) fn partition_markdown_sections(markdown: &str) -> Vec<MarkdownSection> {
    let (frontmatter_raw, body) = split_frontmatter_body(markdown);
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

    let mut sections = Vec::new();
    let first_heading_start = headings.first().map(|h| h.0).unwrap_or(body.len());
    let leading_body = &body[..first_heading_start];

    if !frontmatter_raw.trim().is_empty() || !leading_body.trim().is_empty() {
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
        sections.push(MarkdownSection {
            key_id: key.section_key_id(),
            key,
            title: "Preamble".to_owned(),
            level: 0,
            hash,
            snippet,
        });
    }

    let mut path_stack: Vec<(u8, String)> = Vec::new();
    let mut occurrences: HashMap<Vec<String>, usize> = HashMap::new();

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
        });
    }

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
}
