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
    use std::{fs, future::Future, os::unix::fs::PermissionsExt, pin::Pin};

    use axum::{
        body::{Body, HttpBody},
        http::Request,
    };
    use serde_json::Value;
    use tokio::sync::watch as tokio_watch;
    use tower::ServiceExt;

    use super::*;
    use crate::{
        review::{
            comments::hash_sha256_hex,
            git::GitError,
            routes::router,
            snapshot::build_review_snapshot,
            store::StoreError,
            types::{
                ChangedFile, CommentBody, CommentId, CommentState, CommitSha, FileStatus,
                LineRange, ReviewComment, SnapshotId,
            },
            ClockPort, ReviewStorePort, WorktreeIdentity, WorktreeSnapshot,
        },
        viewer::renderer_client,
    };

    const TEST_TOKEN: &str = "deadbeef01234567deadbeef01234567";

    struct FakeGit {
        snapshot: WorktreeSnapshot,
    }

    impl GitPort for FakeGit {
        fn inspect_worktree<'a>(
            &'a self,
            _invocation_directory: &'a Path,
            _target: Option<&'a Path>,
            _explicit_base: Option<&'a str>,
        ) -> Pin<Box<dyn Future<Output = Result<WorktreeSnapshot, GitError>> + Send + 'a>> {
            let snapshot = self.snapshot.clone();
            Box::pin(async move { Ok(snapshot) })
        }

        fn inspect_worktree_identity<'a>(
            &'a self,
            _invocation_directory: &'a Path,
            _target: Option<&'a Path>,
        ) -> Pin<Box<dyn Future<Output = Result<WorktreeIdentity, GitError>> + Send + 'a>> {
            let identity = WorktreeIdentity {
                worktree: self.snapshot.worktree.clone(),
                git_common_dir: self.snapshot.git_common_dir.clone(),
                branch: self.snapshot.branch.clone(),
                tracked_paths: self.snapshot.tracked_paths.clone(),
                visible_untracked_paths: self.snapshot.visible_untracked_paths.clone(),
            };
            Box::pin(async move { Ok(identity) })
        }

        fn current_branch<'a>(
            &'a self,
            _worktree: &'a Path,
        ) -> Pin<Box<dyn Future<Output = Result<BranchKey, GitError>> + Send + 'a>> {
            let branch = self.snapshot.branch.clone();
            Box::pin(async move { Ok(branch) })
        }
    }

    struct NullStore;

    impl ReviewStorePort for NullStore {
        fn load<'a>(
            &'a self,
            worktree: &'a WorktreeRoot,
            branch: &'a BranchKey,
        ) -> Pin<Box<dyn Future<Output = Result<ReviewRecord, StoreError>> + Send + 'a>> {
            let record = ReviewRecord::new(worktree, branch.clone());
            Box::pin(async move { Ok(record) })
        }

        fn save<'a>(
            &'a self,
            _worktree: &'a WorktreeRoot,
            _record: &'a ReviewRecord,
        ) -> Pin<Box<dyn Future<Output = Result<(), StoreError>> + Send + 'a>> {
            Box::pin(async move { Ok(()) })
        }
    }

    struct FixedClock;

    impl ClockPort for FixedClock {
        fn now_rfc3339(&self) -> String {
            "2026-12-26T00:00:00Z".to_owned()
        }
    }

    async fn response_text(response: Response) -> String {
        let mut body = response.into_body();
        let mut bytes = Vec::new();
        while let Some(chunk) = body.data().await {
            bytes.extend_from_slice(&chunk.unwrap());
        }
        String::from_utf8(bytes).unwrap()
    }

    fn published_comment(
        id: &str,
        severity: Severity,
        anchor: Anchor,
        anchor_hash: Option<&str>,
        snippet: Option<&str>,
        orphaned: bool,
        created_at: &str,
    ) -> ReviewComment {
        ReviewComment {
            id: CommentId::new(id).unwrap(),
            created_at: created_at.to_owned(),
            severity,
            state: CommentState::Published {
                snapshot_sha: CommitSha::new("a".repeat(40)).unwrap(),
            },
            body: CommentBody::new(&format!("body {id}")).unwrap(),
            anchor,
            anchor_hash: anchor_hash.map(str::to_owned),
            snippet: snippet.map(str::to_owned),
            orphaned,
        }
    }

    #[test]
    fn export_ordering_and_draft_exclusion_then_matches_exact_schema_and_order() {
        let worktree = WorktreeRoot::new(std::env::temp_dir()).unwrap();
        let branch = BranchKey::named("refs/heads/feat").unwrap();
        let mut record = ReviewRecord::new(&worktree, branch);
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
        record.comments = vec![
            ReviewComment {
                id: CommentId::new("d1").unwrap(),
                created_at: "2026-12-26T00:00:01Z".into(),
                severity: Severity::Blocker,
                state: CommentState::Draft,
                body: CommentBody::new("draft 1").unwrap(),
                anchor: Anchor::File {
                    path: "docs/a.md".into(),
                },
                anchor_hash: None,
                snippet: None,
                orphaned: false,
            },
            published_comment(
                "05",
                Severity::Nit,
                Anchor::Section {
                    path: "docs/a.md".into(),
                    heading_path: vec!["Two".into()],
                    occurrence: 0,
                },
                Some("h2"),
                Some("two"),
                false,
                "2026-12-26T00:00:05Z",
            ),
            published_comment(
                "04",
                Severity::Blocker,
                Anchor::File {
                    path: "lib/auth.rs".into(),
                },
                None,
                None,
                false,
                "2026-12-26T00:00:04Z",
            ),
            published_comment(
                "03",
                Severity::Blocker,
                Anchor::Lines {
                    path: "lib/auth.rs".into(),
                    range: LineRange::new(10, 10).unwrap(),
                },
                Some("hl"),
                Some("line 10"),
                false,
                "2026-12-26T00:00:03Z",
            ),
            published_comment(
                "02",
                Severity::Blocker,
                Anchor::Section {
                    path: "docs/a.md".into(),
                    heading_path: vec!["Old".into()],
                    occurrence: 0,
                },
                Some("ho"),
                Some("old"),
                true,
                "2026-12-26T00:00:02Z",
            ),
            published_comment(
                "01",
                Severity::Blocker,
                Anchor::Section {
                    path: "docs/a.md".into(),
                    heading_path: vec!["One".into()],
                    occurrence: 0,
                },
                Some("h1"),
                Some("one"),
                false,
                "2026-12-26T00:00:01Z",
            ),
        ];

        let payload = build_export_payload(&record, &record.section_orders, &HashMap::new());
        let ids: Vec<&str> = payload.comments.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, vec!["01", "02", "03", "04", "05"]);

        let json_text = render_export(&payload, ReviewExportFormat::Json).unwrap();
        let value: Value = serde_json::from_str(&json_text).unwrap();
        assert_eq!(value["schema_version"], 1);
        assert_eq!(value["branch"], "refs/heads/feat");
        let first = &value["comments"][0];
        assert_eq!(first["path"], "docs/a.md");
        assert!(first["anchor"].get("path").is_none());
        assert_eq!(first["anchor"]["kind"], "section");
        assert_eq!(first["anchor"]["heading_path"][0], "One");
        assert_eq!(first["anchor"]["occurrence"], 0);
        assert_eq!(first["state"], "published");

        let lines = &value["comments"][2];
        assert_eq!(lines["path"], "lib/auth.rs");
        assert!(lines["anchor"].get("path").is_none());
        assert_eq!(lines["anchor"]["kind"], "lines");
        assert_eq!(lines["anchor"]["start_line"], 10);
        assert_eq!(lines["anchor"]["end_line"], 10);

        let file = &value["comments"][3];
        assert_eq!(file["path"], "lib/auth.rs");
        assert!(file["anchor"].get("path").is_none());
        assert_eq!(file["anchor"]["kind"], "file");
        assert!(file["snippet"].is_null());
    }

    #[test]
    fn empty_export_then_renders_empty_comments_array_and_markdown_notice() {
        let worktree = WorktreeRoot::new(std::env::temp_dir()).unwrap();
        let record = ReviewRecord::new(&worktree, BranchKey::detached());
        let payload = build_export_payload(&record, &record.section_orders, &HashMap::new());

        let md = render_export(&payload, ReviewExportFormat::Markdown).unwrap();
        assert_eq!(md, "No published review comments.\n");

        let json: Value =
            serde_json::from_str(&render_export(&payload, ReviewExportFormat::Json).unwrap())
                .unwrap();
        assert_eq!(json["comments"].as_array().unwrap().len(), 0);
        assert_eq!(json["branch"], "HEAD@detached");
    }

    #[test]
    fn offline_export_evaluation_then_marks_missing_orphaned_and_retains_persisted_on_unreadable() {
        let dir =
            std::env::temp_dir().join(format!("lens-review-export-eval-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("src")).unwrap();
        let unreadable = dir.join("src/secret.rs");
        fs::write(&unreadable, "fn secret() {}\n").unwrap();
        fs::set_permissions(&unreadable, fs::Permissions::from_mode(0o000)).unwrap();

        let root = WorktreeRoot::new(dir.clone()).unwrap();
        let mut record = ReviewRecord::new(&root, BranchKey::named("refs/heads/main").unwrap());
        record.comments = vec![
            published_comment(
                "01",
                Severity::Blocker,
                Anchor::Lines {
                    path: "src/secret.rs".into(),
                    range: LineRange::new(1, 1).unwrap(),
                },
                Some(&hash_sha256_hex("fn secret() {}")),
                Some("fn secret() {}"),
                false,
                "2026-12-26T00:00:01Z",
            ),
            published_comment(
                "02",
                Severity::Question,
                Anchor::File {
                    path: "src/missing.rs".into(),
                },
                None,
                None,
                false,
                "2026-12-26T00:00:02Z",
            ),
        ];
        let tracked = HashSet::from(["src/secret.rs".to_owned(), "src/missing.rs".to_owned()]);
        let (orders, overrides) =
            evaluate_record_for_offline_export(&root, &tracked, &HashSet::new(), &record);
        let payload = build_export_payload(&record, &orders, &overrides);

        fs::set_permissions(&unreadable, fs::Permissions::from_mode(0o600)).unwrap();
        let _ = fs::remove_dir_all(&dir);

        assert!(!payload.comments[0].orphaned);
        assert!(payload.comments[1].orphaned);
    }

    #[tokio::test]
    async fn export_http_route_then_enforces_auth_formats_and_live_section_order() {
        let dir =
            std::env::temp_dir().join(format!("lens-review-export-http-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("docs")).unwrap();
        fs::write(
            dir.join("docs/guide.md"),
            "# First\nfirst body\n# Second\nsecond body\n",
        )
        .unwrap();
        let worktree = WorktreeRoot::new(dir.clone()).unwrap();
        let branch = BranchKey::named("refs/heads/feat").unwrap();
        let ws = WorktreeSnapshot {
            worktree: worktree.clone(),
            git_common_dir: dir.join(".git"),
            branch: branch.clone(),
            base: "origin/main".to_owned(),
            head_sha: CommitSha::new("a".repeat(40)).unwrap(),
            tracked_paths: HashSet::from(["docs/guide.md".to_owned()]),
            visible_untracked_paths: HashSet::new(),
            changed_files: vec![ChangedFile {
                path: "docs/guide.md".to_owned(),
                status: FileStatus::Modified,
            }],
        };
        let mut record = ReviewRecord::new(&worktree, branch.clone());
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
            ReviewComment {
                id: CommentId::new("d1").unwrap(),
                created_at: "2026-12-26T00:00:01Z".into(),
                severity: Severity::Blocker,
                state: CommentState::Draft,
                body: CommentBody::new("draft hidden").unwrap(),
                anchor: Anchor::Section {
                    path: "docs/guide.md".into(),
                    heading_path: vec!["First".into()],
                    occurrence: 0,
                },
                anchor_hash: Some("hd".into()),
                snippet: Some("draft".into()),
                orphaned: false,
            },
            published_comment(
                "02",
                Severity::Blocker,
                Anchor::Section {
                    path: "docs/guide.md".into(),
                    heading_path: vec!["Second".into()],
                    occurrence: 0,
                },
                Some("h2"),
                Some("second body"),
                false,
                "2026-12-26T00:00:02Z",
            ),
            published_comment(
                "01",
                Severity::Blocker,
                Anchor::Section {
                    path: "docs/guide.md".into(),
                    heading_path: vec!["First".into()],
                    occurrence: 0,
                },
                Some("h1"),
                Some("first body"),
                false,
                "2026-12-26T00:00:03Z",
            ),
        ];
        let initial = build_review_snapshot(SnapshotId::new(1), ws.clone());
        let (_shutdown_tx, shutdown_rx) = tokio_watch::channel(false);
        let state = Arc::new(ReviewAppState::new(
            Arc::new(FakeGit { snapshot: ws }),
            Arc::new(NullStore),
            Arc::new(FixedClock),
            None,
            initial,
            record,
            TEST_TOKEN.to_owned(),
            renderer_client().unwrap(),
            "http://127.0.0.1:1".to_owned(),
            shutdown_rx,
        ));
        let app = router(state);

        let unauthorized = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("GET")
                    .uri("/review/export")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(unauthorized.status(), StatusCode::UNAUTHORIZED);

        let default_res = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("GET")
                    .uri("/review/export")
                    .header("X-Lens-Token", TEST_TOKEN)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(default_res.status(), StatusCode::OK);
        assert_eq!(
            default_res
                .headers()
                .get(header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok()),
            Some("text/markdown; charset=utf-8")
        );
        let default_body = response_text(default_res).await;
        assert!(default_body.starts_with("# Review Comments\n"));
        assert!(!default_body.contains("draft hidden"));
        assert!(default_body.find("§ First").unwrap() < default_body.find("§ Second").unwrap());

        let md_res = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("GET")
                    .uri("/review/export?format=markdown")
                    .header("X-Lens-Token", TEST_TOKEN)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(md_res.status(), StatusCode::OK);
        assert_eq!(
            md_res
                .headers()
                .get(header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok()),
            Some("text/markdown; charset=utf-8")
        );
        assert_eq!(response_text(md_res).await, default_body);

        let json_res = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("GET")
                    .uri("/review/export?format=json")
                    .header("X-Lens-Token", TEST_TOKEN)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(json_res.status(), StatusCode::OK);
        assert_eq!(
            json_res
                .headers()
                .get(header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok()),
            Some("application/json")
        );
        let json_value: Value = serde_json::from_str(&response_text(json_res).await).unwrap();
        assert_eq!(json_value["schema_version"], 1);
        let comments = json_value["comments"].as_array().unwrap();
        let ids: Vec<&str> = comments
            .iter()
            .map(|comment| comment["id"].as_str().unwrap())
            .collect();
        assert_eq!(ids, vec!["01", "02"]);

        let invalid_res = app
            .oneshot(
                Request::builder()
                    .method("GET")
                    .uri("/review/export?format=yaml")
                    .header("X-Lens-Token", TEST_TOKEN)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(invalid_res.status(), StatusCode::BAD_REQUEST);
        let _ = fs::remove_dir_all(&dir);
    }
}
