use std::{
    cmp::Ordering,
    collections::{BTreeMap, HashMap, HashSet},
    path::{Path, PathBuf},
    sync::Arc,
};

use anyhow::Result;
use axum::{
    extract::{OriginalUri, State},
    http::{header, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
};
use serde::Serialize;

use super::{
    comments::{evaluate_comment_orphaned, FileAnchorState},
    containment,
    git::GitCliAdapter,
    sections::{partition_markdown_sections, MarkdownSection},
    snapshot::CachedFileEntry,
    state::ReviewAppState,
    store::{resolve_state_dir, AtomicJsonReviewStore},
    types::{
        Anchor, BranchKey, ReviewRecord, SectionKey, Severity, WorktreeRoot, REVIEW_SCHEMA_VERSION,
    },
    views::{error_response, query_param},
    GitPort,
};
use crate::target::{document_kind, DocumentKind};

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
        heading_path: Vec<String>,
        occurrence: usize,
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

enum ExportFileState {
    Text {
        content: String,
        sections: Option<Vec<MarkdownSection>>,
    },
    Binary,
    Oversized,
    MissingOrUnauthorized,
    UnreadableExisting,
}

impl ExportFileState {
    fn as_anchor_state(&self) -> FileAnchorState<'_> {
        match self {
            Self::Text { content, sections } => FileAnchorState::Text {
                content,
                sections: sections.as_deref(),
            },
            Self::Binary => FileAnchorState::Binary,
            Self::Oversized => FileAnchorState::Oversized,
            Self::MissingOrUnauthorized => FileAnchorState::MissingOrUnauthorized,
            Self::UnreadableExisting => FileAnchorState::UnreadableExisting,
        }
    }
}

fn anchor_to_export(anchor: &Anchor) -> ExportAnchor {
    match anchor {
        Anchor::Section {
            heading_path,
            occurrence,
            ..
        } => ExportAnchor::Section {
            heading_path: heading_path.clone(),
            occurrence: *occurrence,
        },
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
        ExportAnchor::Section {
            heading_path,
            occurrence,
        } => {
            let section_index = if comment.orphaned {
                0
            } else {
                section_orders
                    .get(&comment.path)
                    .and_then(|order| {
                        order.iter().position(|key| {
                            &key.heading_path == heading_path && key.occurrence == *occurrence
                        })
                    })
                    .unwrap_or(usize::MAX)
            };
            AnchorSortKey {
                orphaned_rank,
                kind_rank: 0,
                section_index,
                start_line: 0,
                end_line: 0,
                heading_path,
                occurrence: *occurrence,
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
) -> ReviewExportPayload {
    let mut comments: Vec<ExportComment> = record
        .comments
        .iter()
        .filter_map(|comment| {
            let snapshot_sha = comment.snapshot_sha()?;
            let orphaned = orphaned_overrides
                .get(comment.id.as_str())
                .copied()
                .unwrap_or(comment.orphaned);
            Some(ExportComment {
                id: comment.id.as_str().to_owned(),
                severity: comment.severity,
                state: "published",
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
        ExportAnchor::Section {
            heading_path,
            occurrence,
        } => {
            if heading_path.is_empty() {
                format!("{path} (Preamble)")
            } else if *occurrence == 0 {
                format!("{path} § {}", heading_path.join(" > "))
            } else {
                format!(
                    "{path} § {} (#{})",
                    heading_path.join(" > "),
                    occurrence + 1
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

fn inspect_file_for_export(
    root: &WorktreeRoot,
    relative_path: &str,
    tracked_paths: &HashSet<String>,
    visible_untracked_paths: &HashSet<String>,
) -> ExportFileState {
    match containment::open_and_read_contained(
        root,
        relative_path,
        tracked_paths,
        visible_untracked_paths,
    ) {
        containment::ContainedFileResolution::Text { path, content, .. } => {
            let sections = matches!(
                document_kind(Path::new(&path)),
                Some(DocumentKind::Markdown)
            )
            .then(|| partition_markdown_sections(&content));
            ExportFileState::Text { content, sections }
        }
        containment::ContainedFileResolution::Binary { .. } => ExportFileState::Binary,
        containment::ContainedFileResolution::Oversized { .. } => ExportFileState::Oversized,
        containment::ContainedFileResolution::NotFoundOrUnauthorized => {
            ExportFileState::MissingOrUnauthorized
        }
        containment::ContainedFileResolution::UnreadableExisting => {
            ExportFileState::UnreadableExisting
        }
    }
}

fn evaluate_record_for_offline_export(
    worktree: &WorktreeRoot,
    tracked_paths: &HashSet<String>,
    visible_untracked_paths: &HashSet<String>,
    record: &ReviewRecord,
) -> (BTreeMap<String, Vec<SectionKey>>, HashMap<String, bool>) {
    let mut section_orders = record.section_orders.clone();
    let mut file_states: HashMap<String, ExportFileState> = HashMap::new();
    let mut orphaned_overrides = HashMap::new();

    for comment in &record.comments {
        if comment.snapshot_sha().is_none() {
            continue;
        }
        let path = comment.anchor.path();
        let file_state = file_states.entry(path.to_owned()).or_insert_with(|| {
            inspect_file_for_export(worktree, path, tracked_paths, visible_untracked_paths)
        });
        if let ExportFileState::Text {
            sections: Some(sections),
            ..
        } = file_state
        {
            section_orders.insert(
                path.to_owned(),
                sections.iter().map(|section| section.key.clone()).collect(),
            );
        }
        let orphaned = evaluate_comment_orphaned(comment, file_state.as_anchor_state());
        orphaned_overrides.insert(comment.id.as_str().to_owned(), orphaned);
    }

    (section_orders, orphaned_overrides)
}

pub(crate) async fn export_review(
    path: Option<PathBuf>,
    format: ReviewExportFormat,
) -> Result<String> {
    let invocation_directory = std::env::current_dir()?;
    let identity = GitCliAdapter
        .inspect_worktree_identity(&invocation_directory, path.as_deref())
        .await?;
    let state_dir_override = std::env::var_os("LENS_STATE_DIR").map(PathBuf::from);
    let xdg_state_home = std::env::var_os("XDG_STATE_HOME").map(PathBuf::from);
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let state_dir = resolve_state_dir(
        &invocation_directory,
        state_dir_override.as_deref(),
        xdg_state_home.as_deref(),
        home.as_deref(),
    )?;
    let record = AtomicJsonReviewStore::load_readonly(
        state_dir,
        &identity.worktree,
        &identity.git_common_dir,
        &identity.branch,
    )
    .await?;
    let worktree = identity.worktree;
    let tracked = identity.tracked_paths;
    let untracked = identity.visible_untracked_paths;
    let payload = tokio::task::spawn_blocking(move || {
        let (section_orders, orphaned_overrides) =
            evaluate_record_for_offline_export(&worktree, &tracked, &untracked, &record);
        build_export_payload(&record, &section_orders, &orphaned_overrides)
    })
    .await?;
    Ok(render_export(&payload, format)?)
}

fn live_section_orders(
    state: &ReviewAppState,
    record: &ReviewRecord,
) -> BTreeMap<String, Vec<SectionKey>> {
    let mut section_orders = record.section_orders.clone();
    let cache = state
        .snapshots
        .read()
        .expect("snapshot cache lock should not poison");
    let head = cache.head();
    for (path, entry) in head.changed_contents.iter().chain(head.viewed_files.iter()) {
        if let CachedFileEntry::Text {
            sections: Some(sections),
            ..
        } = entry
        {
            section_orders.insert(
                path.clone(),
                sections.iter().map(|section| section.key.clone()).collect(),
            );
        }
    }
    section_orders
}

pub(super) async fn export_handler(
    State(state): State<Arc<ReviewAppState>>,
    OriginalUri(uri): OriginalUri,
) -> Response {
    let format = match query_param(&uri, "format") {
        None | Some("markdown") => ReviewExportFormat::Markdown,
        Some("json") => ReviewExportFormat::Json,
        Some(other) => {
            return error_response(
                StatusCode::BAD_REQUEST,
                "invalid_format",
                format!("Unsupported export format '{other}'; expected 'json' or 'markdown'."),
            );
        }
    };
    let record = state
        .record
        .read()
        .expect("record lock should not poison")
        .clone();
    let section_orders = live_section_orders(&state, &record);
    let payload = build_export_payload(&record, &section_orders, &HashMap::new());
    let content_type = match format {
        ReviewExportFormat::Json => "application/json",
        ReviewExportFormat::Markdown => "text/markdown; charset=utf-8",
    };
    match render_export(&payload, format) {
        Ok(body) => (
            [(header::CONTENT_TYPE, HeaderValue::from_static(content_type))],
            body,
        )
            .into_response(),
        Err(err) => error_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            "export_error",
            err.to_string(),
        ),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::*;
    use crate::review::{
        comments::hash_sha256_hex,
        test_support::{
            response_text, CommentBuilder, ReviewTestHarness, SnapshotBuilder, TempWorktree,
        },
    };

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

        let payload = build_export_payload(&record, &record.section_orders, &HashMap::new());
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
        let payload = build_export_payload(&record, &record.section_orders, &HashMap::new());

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
    fn offline_export_evaluation_then_marks_missing_orphaned_and_retains_persisted_on_unreadable() {
        let wt = TempWorktree::new("export-eval");
        wt.write_mode("src/secret.rs", b"fn secret() {}\n", 0o000);
        let sha = "a".repeat(40);
        let mut record = ReviewRecord::new(wt.root(), BranchKey::named("refs/heads/main").unwrap());
        record.comments = vec![
            CommentBuilder::new("01")
                .severity(Severity::Blocker)
                .published(&sha)
                .lines("src/secret.rs", 1, 1)
                .anchor_hash(&hash_sha256_hex("fn secret() {}"))
                .snippet("fn secret() {}")
                .created_at("2026-12-26T00:00:01Z")
                .build(),
            CommentBuilder::new("02")
                .severity(Severity::Question)
                .published(&sha)
                .file("src/missing.rs")
                .created_at("2026-12-26T00:00:02Z")
                .build(),
        ];
        let tracked = HashSet::from(["src/secret.rs".to_owned(), "src/missing.rs".to_owned()]);
        let (orders, overrides) =
            evaluate_record_for_offline_export(wt.root(), &tracked, &HashSet::new(), &record);
        let payload = build_export_payload(&record, &orders, &overrides);

        assert!(!payload.comments[0].orphaned);
        assert!(payload.comments[1].orphaned);
    }

    fn export_http_fixture(prefix: &str) -> (TempWorktree, ReviewTestHarness) {
        let wt = TempWorktree::new(prefix);
        wt.write(
            "docs/guide.md",
            b"# First\nfirst body\n# Second\nsecond body\n",
        );
        let ws = SnapshotBuilder::new()
            .branch("refs/heads/feat")
            .tracked(["docs/guide.md"])
            .modified("docs/guide.md")
            .build(wt.root());
        let sha = "a".repeat(40);
        let mut record = ReviewRecord::new(wt.root(), ws.branch.clone());
        record.section_orders.insert(
            "docs/guide.md".to_owned(),
            vec![
                SectionKey {
                    heading_path: vec!["Second".to_owned()],
                    occurrence: 0,
                },
                SectionKey {
                    heading_path: vec!["First".to_owned()],
                    occurrence: 0,
                },
            ],
        );
        record.comments = vec![
            CommentBuilder::new("d1")
                .severity(Severity::Blocker)
                .body("draft hidden")
                .section("docs/guide.md", &["First"], 0)
                .anchor_hash("hd")
                .snippet("draft")
                .created_at("2026-12-26T00:00:01Z")
                .build(),
            CommentBuilder::new("02")
                .severity(Severity::Blocker)
                .published(&sha)
                .section("docs/guide.md", &["Second"], 0)
                .anchor_hash("h2")
                .snippet("second body")
                .created_at("2026-12-26T00:00:02Z")
                .build(),
            CommentBuilder::new("01")
                .severity(Severity::Blocker)
                .published(&sha)
                .section("docs/guide.md", &["First"], 0)
                .anchor_hash("h1")
                .snippet("first body")
                .created_at("2026-12-26T00:00:03Z")
                .build(),
        ];
        let harness = ReviewTestHarness::with_record(ws, record);
        (wt, harness)
    }

    #[tokio::test]
    async fn export_http_route_then_rejects_unauthenticated_and_invalid_format() {
        let (_wt, harness) = export_http_fixture("export-http-errors");

        let unauth = harness.unauthed_get("/review/export").await;
        assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);

        let (bad_status, bad_json) = harness.get_json("/review/export?format=yaml").await;
        assert_eq!(bad_status, StatusCode::BAD_REQUEST);
        assert_eq!(bad_json["error"], "invalid_format");
    }

    #[tokio::test]
    async fn export_http_route_then_serves_markdown_and_json_in_live_section_order() {
        let (_wt, harness) = export_http_fixture("export-http-formats");

        let mut default_md = None;
        for (uri, expected_ct) in [
            ("/review/export", "text/markdown; charset=utf-8"),
            (
                "/review/export?format=markdown",
                "text/markdown; charset=utf-8",
            ),
            ("/review/export?format=json", "application/json"),
        ] {
            let res = harness.get(uri).await;
            assert_eq!(res.status(), StatusCode::OK, "uri {uri}");
            assert_eq!(
                res.headers()
                    .get(header::CONTENT_TYPE)
                    .and_then(|v| v.to_str().ok()),
                Some(expected_ct),
                "uri {uri}"
            );
            let body = response_text(res).await;
            if expected_ct == "application/json" {
                let json: Value = serde_json::from_str(&body).unwrap();
                assert_eq!(json["schema_version"], 1);
                let ids: Vec<&str> = json["comments"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|c| c["id"].as_str().unwrap())
                    .collect();
                assert_eq!(ids, vec!["01", "02"]);
            } else {
                assert!(body.starts_with("# Review Comments\n"));
                assert!(!body.contains("draft hidden"));
                assert!(body.find("§ First").unwrap() < body.find("§ Second").unwrap());
                if let Some(expected) = &default_md {
                    assert_eq!(&body, expected);
                } else {
                    default_md = Some(body);
                }
            }
        }
    }
}
