use std::{
    cmp::Ordering,
    collections::{BTreeMap, HashMap},
};

use serde::Serialize;

use super::types::{Anchor, BranchKey, ReviewRecord, SectionKey, Severity, REVIEW_SCHEMA_VERSION};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ReviewExportFormat {
    #[default]
    Markdown,
    Json,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum ExportAnchor {
    Section {
        #[serde(flatten)]
        key: SectionKey,
    },
    Lines {
        start_line: usize,
        end_line: usize,
    },
    File,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub(crate) struct ExportComment {
    pub(crate) id: String,
    pub(crate) severity: Severity,
    pub(crate) state: &'static str,
    pub(crate) resolved: bool,
    pub(crate) path: String,
    pub(crate) anchor: ExportAnchor,
    pub(crate) snippet: Option<String>,
    pub(crate) snapshot_sha: String,
    pub(crate) body: String,
    pub(crate) orphaned: bool,
    pub(crate) created_at: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub(crate) struct ReviewExportPayload {
    pub(crate) schema_version: u32,
    pub(crate) worktree: String,
    pub(crate) branch: BranchKey,
    pub(crate) comments: Vec<ExportComment>,
}

fn anchor_to_export(anchor: &Anchor) -> ExportAnchor {
    match anchor {
        Anchor::Section { key, .. } => ExportAnchor::Section { key: key.clone() },
        Anchor::Lines { range, .. } => ExportAnchor::Lines {
            start_line: range.start_line().get(),
            end_line: range.end_line().get(),
        },
        Anchor::File { .. } => ExportAnchor::File,
    }
}

#[derive(Eq, PartialEq)]
struct AnchorSortKey<'a> {
    orphaned_rank: u8,
    kind_rank: u8,
    section_index: usize,
    start_line: usize,
    end_line: usize,
    heading_path: &'a [String],
    occurrence: usize,
}

impl Ord for AnchorSortKey<'_> {
    fn cmp(&self, other: &Self) -> Ordering {
        self.orphaned_rank
            .cmp(&other.orphaned_rank)
            .then_with(|| self.kind_rank.cmp(&other.kind_rank))
            .then_with(|| self.section_index.cmp(&other.section_index))
            .then_with(|| self.start_line.cmp(&other.start_line))
            .then_with(|| self.end_line.cmp(&other.end_line))
            .then_with(|| self.heading_path.cmp(other.heading_path))
            .then_with(|| self.occurrence.cmp(&other.occurrence))
    }
}

impl PartialOrd for AnchorSortKey<'_> {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

fn anchor_sort_key<'a>(
    comment: &'a ExportComment,
    section_orders: &BTreeMap<String, Vec<SectionKey>>,
) -> AnchorSortKey<'a> {
    let orphaned_rank = u8::from(comment.orphaned);
    match &comment.anchor {
        ExportAnchor::Section { key } => {
            let section_index = if comment.orphaned {
                0
            } else {
                section_orders
                    .get(&comment.path)
                    .and_then(|order| order.iter().position(|entry| entry == key))
                    .unwrap_or(usize::MAX)
            };
            AnchorSortKey {
                orphaned_rank,
                kind_rank: 0,
                section_index,
                start_line: 0,
                end_line: 0,
                heading_path: &key.heading_path,
                occurrence: key.occurrence,
            }
        }
        ExportAnchor::Lines {
            start_line,
            end_line,
        } => AnchorSortKey {
            orphaned_rank,
            kind_rank: 1,
            section_index: 0,
            start_line: *start_line,
            end_line: *end_line,
            heading_path: &[],
            occurrence: 0,
        },
        ExportAnchor::File => AnchorSortKey {
            orphaned_rank,
            kind_rank: 2,
            section_index: 0,
            start_line: 0,
            end_line: 0,
            heading_path: &[],
            occurrence: 0,
        },
    }
}

pub(crate) fn build_export_payload(
    record: &ReviewRecord,
    section_orders: &BTreeMap<String, Vec<SectionKey>>,
    orphaned_overrides: &HashMap<String, bool>,
    include_resolved: bool,
) -> ReviewExportPayload {
    let mut comments: Vec<ExportComment> = record
        .comments
        .iter()
        .filter_map(|comment| {
            let snapshot_sha = comment.snapshot_sha()?;
            let resolved = comment.is_resolved();
            if !include_resolved && resolved {
                return None;
            }
            let orphaned = orphaned_overrides
                .get(comment.id.as_str())
                .copied()
                .unwrap_or(comment.orphaned);
            Some(ExportComment {
                id: comment.id.as_str().to_owned(),
                severity: comment.severity,
                state: "published",
                resolved,
                path: comment.anchor.path().to_owned(),
                anchor: anchor_to_export(&comment.anchor),
                snippet: comment.snippet.clone(),
                snapshot_sha: snapshot_sha.as_str().to_owned(),
                body: comment.body.as_str().to_owned(),
                orphaned,
                created_at: comment.created_at.clone(),
            })
        })
        .collect();

    comments.sort_by(|a, b| {
        a.severity
            .cmp(&b.severity)
            .then_with(|| a.path.cmp(&b.path))
            .then_with(|| {
                anchor_sort_key(a, section_orders).cmp(&anchor_sort_key(b, section_orders))
            })
            .then_with(|| a.created_at.cmp(&b.created_at))
            .then_with(|| a.id.cmp(&b.id))
    });

    ReviewExportPayload {
        schema_version: REVIEW_SCHEMA_VERSION,
        worktree: record.worktree.clone(),
        branch: record.branch.clone(),
        comments,
    }
}

fn format_anchor_label(path: &str, anchor: &ExportAnchor) -> String {
    match anchor {
        ExportAnchor::Section { key } => {
            if key.heading_path.is_empty() {
                format!("{path} (Preamble)")
            } else if key.occurrence == 0 {
                format!("{path} § {}", key.heading_path.join(" > "))
            } else {
                format!(
                    "{path} § {} (#{})",
                    key.heading_path.join(" > "),
                    key.occurrence + 1
                )
            }
        }
        ExportAnchor::Lines {
            start_line,
            end_line,
        } => {
            if start_line == end_line {
                format!("{path}#L{start_line}")
            } else {
                format!("{path}#L{start_line}-L{end_line}")
            }
        }
        ExportAnchor::File => format!("{path} (file)"),
    }
}

pub(crate) fn render_export_markdown(payload: &ReviewExportPayload) -> String {
    if payload.comments.is_empty() {
        return "No published review comments.\n".to_owned();
    }
    let mut out = String::new();
    out.push_str("# Review Comments\n\n");
    out.push_str(&format!("- Worktree: `{}`\n", payload.worktree));
    out.push_str(&format!("- Branch: `{}`\n", payload.branch));
    for comment in &payload.comments {
        let severity = match comment.severity {
            Severity::Blocker => "Blocker",
            Severity::Question => "Question",
            Severity::Nit => "Nit",
        };
        let orphaned_tag = if comment.orphaned { " [orphaned]" } else { "" };
        let short_sha = &comment.snapshot_sha[..comment.snapshot_sha.len().min(7)];
        let location = format_anchor_label(&comment.path, &comment.anchor);
        out.push_str(&format!("\n## [{severity}]{orphaned_tag} {location}\n\n"));
        out.push_str(&format!(
            "- ID: `{}`\n- Snapshot: `{short_sha}`\n- Created: `{}`\n\n",
            comment.id, comment.created_at
        ));
        if let Some(snippet) = &comment.snippet {
            if !snippet.is_empty() {
                for line in snippet.split('\n') {
                    out.push_str("> ");
                    out.push_str(line);
                    out.push('\n');
                }
                out.push('\n');
            }
        }
        out.push_str(&comment.body);
        out.push('\n');
    }
    out
}

pub(crate) fn render_export(
    payload: &ReviewExportPayload,
    format: ReviewExportFormat,
) -> Result<String, serde_json::Error> {
    match format {
        ReviewExportFormat::Json => serde_json::to_string(payload),
        ReviewExportFormat::Markdown => Ok(render_export_markdown(payload)),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::*;
    use crate::review::test_support::{CommentBuilder, TempWorktree};

    #[test]
    fn export_ordering_and_draft_exclusion_then_matches_exact_schema_and_order() {
        let wt = TempWorktree::new("export-order");
        let branch = BranchKey::named("refs/heads/feat").unwrap();
        let mut record = ReviewRecord::new(wt.root(), branch);
        record.section_orders.insert(
            "docs/a.md".into(),
            vec![
                SectionKey {
                    heading_path: vec!["One".into()],
                    occurrence: 0,
                },
                SectionKey {
                    heading_path: vec!["Two".into()],
                    occurrence: 0,
                },
            ],
        );
        let sha = "a".repeat(40);
        record.comments = vec![
            CommentBuilder::new("d1")
                .created_at("2026-12-26T00:00:01Z")
                .body("draft 1")
                .file("docs/a.md")
                .build(),
            CommentBuilder::new("05")
                .severity(Severity::Nit)
                .published(&sha)
                .section("docs/a.md", &["Two"], 0)
                .anchor_hash("h2")
                .snippet("two")
                .created_at("2026-12-26T00:00:05Z")
                .build(),
            CommentBuilder::new("04")
                .severity(Severity::Blocker)
                .published(&sha)
                .file("lib/auth.rs")
                .created_at("2026-12-26T00:00:04Z")
                .build(),
            CommentBuilder::new("03")
                .severity(Severity::Blocker)
                .published(&sha)
                .lines("lib/auth.rs", 10, 10)
                .anchor_hash("hl")
                .snippet("line 10")
                .created_at("2026-12-26T00:00:03Z")
                .build(),
            CommentBuilder::new("02")
                .severity(Severity::Blocker)
                .published(&sha)
                .section("docs/a.md", &["Old"], 0)
                .anchor_hash("ho")
                .snippet("old")
                .orphaned(true)
                .created_at("2026-12-26T00:00:02Z")
                .build(),
            CommentBuilder::new("01")
                .severity(Severity::Blocker)
                .published(&sha)
                .section("docs/a.md", &["One"], 0)
                .anchor_hash("h1")
                .snippet("one")
                .created_at("2026-12-26T00:00:01Z")
                .build(),
        ];

        let payload = build_export_payload(&record, &record.section_orders, &HashMap::new(), false);
        let ids: Vec<&str> = payload.comments.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, vec!["01", "02", "03", "04", "05"]);

        let value: Value =
            serde_json::from_str(&render_export(&payload, ReviewExportFormat::Json).unwrap())
                .unwrap();
        assert_eq!(value["schema_version"], 1);
        assert_eq!(value["branch"], "refs/heads/feat");
        assert_eq!(value["comments"][0]["path"], "docs/a.md");
        assert!(value["comments"][0]["anchor"].get("path").is_none());
        assert_eq!(value["comments"][0]["anchor"]["kind"], "section");
        assert_eq!(value["comments"][0]["anchor"]["heading_path"][0], "One");
        assert_eq!(value["comments"][0]["anchor"]["occurrence"], 0);
        assert_eq!(value["comments"][0]["state"], "published");
        assert_eq!(value["comments"][0]["resolved"], false);
        assert_eq!(value["comments"][2]["path"], "lib/auth.rs");
        assert!(value["comments"][2]["anchor"].get("path").is_none());
        assert_eq!(value["comments"][2]["anchor"]["kind"], "lines");
        assert_eq!(value["comments"][2]["anchor"]["start_line"], 10);
        assert_eq!(value["comments"][2]["anchor"]["end_line"], 10);
        assert_eq!(value["comments"][3]["path"], "lib/auth.rs");
        assert!(value["comments"][3]["anchor"].get("path").is_none());
        assert_eq!(value["comments"][3]["anchor"]["kind"], "file");
        assert!(value["comments"][3]["snippet"].is_null());
    }

    #[test]
    fn empty_export_then_renders_empty_comments_array_and_markdown_notice() {
        let wt = TempWorktree::new("export-empty");
        let record = ReviewRecord::new(wt.root(), BranchKey::detached());
        let payload = build_export_payload(&record, &record.section_orders, &HashMap::new(), false);

        assert_eq!(
            render_export(&payload, ReviewExportFormat::Markdown).unwrap(),
            "No published review comments.\n"
        );
        let json: Value =
            serde_json::from_str(&render_export(&payload, ReviewExportFormat::Json).unwrap())
                .unwrap();
        assert_eq!(json["comments"].as_array().unwrap().len(), 0);
        assert_eq!(json["branch"], "HEAD@detached");
    }

    #[test]
    fn export_include_resolved_then_filters_resolved_published_and_always_excludes_drafts() {
        let wt = TempWorktree::new("export-resolved-filter");
        let branch = BranchKey::named("refs/heads/feat").unwrap();
        let mut record = ReviewRecord::new(wt.root(), branch);
        let sha = "b".repeat(40);
        record.comments = vec![
            CommentBuilder::new("d1")
                .body("draft note")
                .file("lib/a.rs")
                .created_at("2026-12-26T00:00:01Z")
                .build(),
            CommentBuilder::new("a1")
                .severity(Severity::Blocker)
                .published(&sha)
                .body("open note")
                .file("lib/a.rs")
                .created_at("2026-12-26T00:00:02Z")
                .build(),
            CommentBuilder::new("a2")
                .severity(Severity::Blocker)
                .published(&sha)
                .resolved(true)
                .body("done note")
                .file("lib/a.rs")
                .created_at("2026-12-26T00:00:03Z")
                .build(),
        ];

        let default_payload =
            build_export_payload(&record, &record.section_orders, &HashMap::new(), false);
        let default_ids: Vec<&str> = default_payload
            .comments
            .iter()
            .map(|c| c.id.as_str())
            .collect();
        assert_eq!(default_ids, vec!["a1"]);

        let included_payload =
            build_export_payload(&record, &record.section_orders, &HashMap::new(), true);
        let included_json: Value = serde_json::from_str(
            &render_export(&included_payload, ReviewExportFormat::Json).unwrap(),
        )
        .unwrap();
        assert_eq!(included_json["schema_version"], 1);
        let rows = included_json["comments"].as_array().unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0]["id"], "a1");
        assert_eq!(rows[0]["resolved"], false);
        assert_eq!(rows[1]["id"], "a2");
        assert_eq!(rows[1]["resolved"], true);
    }
}
