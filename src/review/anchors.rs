use std::{
    borrow::Cow,
    collections::{BTreeMap, HashMap},
    path::Path,
};

use sha2::{Digest, Sha256};

use super::{
    containment::{ContainedFileResolution, ContainedScope},
    sections::{partition_markdown_sections, MarkdownSection},
    snapshot::{build_review_snapshot, load_cached_file_entry, CachedFileEntry, ReviewSnapshot},
    types::{Anchor, FileStatus, LineRange, ReviewComment, ReviewRecord, SectionKey, SnapshotId},
    WorktreeSnapshot,
};
use crate::target::{document_kind, DocumentKind};

pub(crate) enum FileAnchorState<'a> {
    Text {
        content: Cow<'a, str>,
        sections: Option<Cow<'a, [MarkdownSection]>>,
    },
    Binary,
    Oversized,
    MissingOrUnauthorized,
    UnreadableExisting,
}

#[derive(Debug, Eq, PartialEq)]
pub(crate) enum AnchorMetadataError {
    UnknownSection,
    InvalidAnchor(&'static str),
    InvalidLineRange(String),
}

pub(crate) fn normalize_newlines(text: &str) -> String {
    text.replace("\r\n", "\n")
}

pub(crate) fn split_normalized_lines(normalized: &str) -> Vec<&str> {
    let trimmed = normalized.strip_suffix('\n').unwrap_or(normalized);
    if trimmed.is_empty() {
        if normalized.is_empty() {
            Vec::new()
        } else {
            vec![""]
        }
    } else {
        trimmed.split('\n').collect()
    }
}

pub(crate) fn hash_sha256_hex(text: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(text.as_bytes());
    format!("{:x}", hasher.finalize())
}

pub(crate) fn line_slice_hash_and_snippet(
    content: &str,
    range: LineRange,
) -> Result<(String, String), String> {
    let normalized = normalize_newlines(content);
    let lines = split_normalized_lines(&normalized);
    range
        .check_bounds(lines.len())
        .map_err(|err| err.to_string())?;
    let start = range.start_line().get() - 1;
    let end = range.end_line().get();
    let snippet = lines[start..end].join("\n");
    let hash = hash_sha256_hex(&snippet);
    Ok((hash, snippet))
}

pub(crate) fn compute_anchor_metadata(
    path: &str,
    anchor: &Anchor,
    entry: &CachedFileEntry,
) -> Result<(Option<String>, Option<String>), AnchorMetadataError> {
    let is_markdown = matches!(document_kind(Path::new(path)), Some(DocumentKind::Markdown));
    match (is_markdown, anchor, entry) {
        (
            true,
            Anchor::Section { key, .. },
            CachedFileEntry::Text {
                sections: Some(sections),
                ..
            },
        ) => {
            let section = sections
                .iter()
                .find(|section| section.key == *key)
                .ok_or(AnchorMetadataError::UnknownSection)?;
            Ok((Some(section.hash.clone()), Some(section.snippet.clone())))
        }
        (true, Anchor::Section { .. }, _) => Err(AnchorMetadataError::InvalidAnchor(
            "Deleted, oversized, or binary files cannot be commented on.",
        )),
        (true, Anchor::Lines { .. } | Anchor::File { .. }, _) => Err(
            AnchorMetadataError::InvalidAnchor("Markdown files only support section anchors."),
        ),
        (false, Anchor::Section { .. }, _) => Err(AnchorMetadataError::InvalidAnchor(
            "Section anchors are only supported on Markdown files.",
        )),
        (false, Anchor::Lines { range, .. }, CachedFileEntry::Text { content, .. }) => {
            line_slice_hash_and_snippet(content, *range)
                .map(|(hash, snippet)| (Some(hash), Some(snippet)))
                .map_err(AnchorMetadataError::InvalidLineRange)
        }
        (false, Anchor::Lines { .. }, _) => Err(AnchorMetadataError::InvalidAnchor(
            "Line comments require a non-deleted, non-oversized UTF-8 text file.",
        )),
        (false, Anchor::File { .. }, CachedFileEntry::Text { .. }) => Ok((None, None)),
        (false, Anchor::File { .. }, _) => Err(AnchorMetadataError::InvalidAnchor(
            "File comments require a non-deleted, non-oversized UTF-8 text file.",
        )),
    }
}

pub(crate) fn evaluate_comment_orphaned(
    comment: &ReviewComment,
    file_state: &FileAnchorState<'_>,
) -> bool {
    match file_state {
        FileAnchorState::UnreadableExisting => comment.orphaned,
        FileAnchorState::MissingOrUnauthorized => true,
        FileAnchorState::Binary | FileAnchorState::Oversized => {
            !matches!(comment.anchor, Anchor::File { .. })
        }
        FileAnchorState::Text { content, sections } => match &comment.anchor {
            Anchor::File { .. } => false,
            Anchor::Section { key, .. } => {
                let Some(sections) = sections.as_deref() else {
                    return true;
                };
                let Some(section) = sections.iter().find(|section| section.key == *key) else {
                    return true;
                };
                comment.anchor_hash.as_deref() != Some(section.hash.as_str())
            }
            Anchor::Lines { range, .. } => match line_slice_hash_and_snippet(content, *range) {
                Ok((hash, _)) => comment.anchor_hash.as_deref() != Some(hash.as_str()),
                Err(_) => true,
            },
        },
    }
}

pub(crate) fn cached_entry_anchor_state(entry: Option<&CachedFileEntry>) -> FileAnchorState<'_> {
    match entry {
        None | Some(CachedFileEntry::Deleted) => FileAnchorState::MissingOrUnauthorized,
        Some(CachedFileEntry::Binary { .. }) => FileAnchorState::Binary,
        Some(CachedFileEntry::Oversized { .. }) => FileAnchorState::Oversized,
        Some(CachedFileEntry::Text {
            content, sections, ..
        }) => FileAnchorState::Text {
            content: Cow::Borrowed(content.as_str()),
            sections: sections.as_deref().map(Cow::Borrowed),
        },
    }
}

pub(crate) fn inspect_file_anchor_state(
    scope: ContainedScope<'_>,
    relative_path: &str,
) -> FileAnchorState<'static> {
    match scope.open_and_read(relative_path) {
        ContainedFileResolution::Text { path, content, .. } => {
            let sections = matches!(
                document_kind(Path::new(&path)),
                Some(DocumentKind::Markdown)
            )
            .then(|| Cow::Owned(partition_markdown_sections(&content)));
            FileAnchorState::Text {
                content: Cow::Owned(content),
                sections,
            }
        }
        ContainedFileResolution::Binary { .. } => FileAnchorState::Binary,
        ContainedFileResolution::Oversized { .. } => FileAnchorState::Oversized,
        ContainedFileResolution::NotFoundOrUnauthorized => FileAnchorState::MissingOrUnauthorized,
        ContainedFileResolution::UnreadableExisting => FileAnchorState::UnreadableExisting,
    }
}

pub(crate) fn evaluate_record_for_offline_export(
    scope: ContainedScope<'_>,
    record: &ReviewRecord,
) -> (BTreeMap<String, Vec<SectionKey>>, HashMap<String, bool>) {
    let mut section_orders = record.section_orders.clone();
    let mut file_states: HashMap<String, FileAnchorState<'static>> = HashMap::new();
    let mut orphaned_overrides = HashMap::new();

    for comment in &record.comments {
        if comment.snapshot_sha().is_none() {
            continue;
        }
        let path = comment.anchor.path();
        let file_state = file_states
            .entry(path.to_owned())
            .or_insert_with(|| inspect_file_anchor_state(scope, path));
        if let FileAnchorState::Text {
            sections: Some(sections),
            ..
        } = file_state
        {
            section_orders.insert(
                path.to_owned(),
                sections.iter().map(|section| section.key.clone()).collect(),
            );
        }
        let orphaned = evaluate_comment_orphaned(comment, file_state);
        orphaned_overrides.insert(comment.id.as_str().to_owned(), orphaned);
    }

    (section_orders, orphaned_overrides)
}

pub(crate) fn collect_uncached_comment_paths(
    record: &ReviewRecord,
    snapshot: &ReviewSnapshot,
) -> Vec<String> {
    let mut paths: Vec<String> = record
        .comments
        .iter()
        .map(|comment| comment.anchor.path())
        .filter(|path| {
            !snapshot.deleted_paths.contains(*path)
                && !snapshot.changed_contents.contains_key(*path)
        })
        .map(str::to_owned)
        .collect();
    paths.sort();
    paths.dedup();
    paths
}

pub(crate) fn load_uncached_comment_entries(
    snapshot: &ReviewSnapshot,
    paths: &[String],
) -> HashMap<String, Option<CachedFileEntry>> {
    let scope = snapshot.contained_scope();
    paths
        .iter()
        .map(|path| {
            let entry = load_cached_file_entry(scope, path);
            (path.clone(), entry)
        })
        .collect()
}

pub(crate) fn recompute_orphaned_comments_with_extra(
    record: &mut ReviewRecord,
    snapshot: &ReviewSnapshot,
    extra: &HashMap<String, Option<CachedFileEntry>>,
) -> bool {
    let mut changed = false;
    let mut updated_orders: BTreeMap<String, Vec<SectionKey>> = BTreeMap::new();

    for comment in &mut record.comments {
        let path = comment.anchor.path();
        let entry = if snapshot.deleted_paths.contains(path) {
            None
        } else if let Some(cached) = snapshot.changed_contents.get(path) {
            Some(cached)
        } else {
            extra.get(path).and_then(Option::as_ref)
        };
        if let Some(CachedFileEntry::Text {
            sections: Some(sections),
            ..
        }) = entry
        {
            if !snapshot.changed_contents.contains_key(path) {
                updated_orders
                    .entry(path.to_owned())
                    .or_insert_with(|| sections.iter().map(|s| s.key.clone()).collect());
            }
        }
        let next_orphaned = evaluate_comment_orphaned(comment, &cached_entry_anchor_state(entry));
        if comment.orphaned != next_orphaned {
            comment.orphaned = next_orphaned;
            changed = true;
        }
    }

    for (path, order) in updated_orders {
        if record.section_orders.get(&path) != Some(&order) {
            record.section_orders.insert(path, order);
            changed = true;
        }
    }

    changed
}

pub(crate) fn recompute_orphaned_comments_for_snapshot(
    record: &mut ReviewRecord,
    snapshot: &ReviewSnapshot,
) -> bool {
    let missing_paths = collect_uncached_comment_paths(record, snapshot);
    let extra = load_uncached_comment_entries(snapshot, &missing_paths);
    recompute_orphaned_comments_with_extra(record, snapshot, &extra)
}

pub(crate) fn sync_section_orders(record: &mut ReviewRecord, snapshot: &ReviewSnapshot) -> bool {
    let mut changed = false;
    for file in &snapshot.changed_files {
        if matches!(file.status, FileStatus::Deleted) {
            continue;
        }
        let Some(CachedFileEntry::Text {
            sections: Some(sections),
            ..
        }) = snapshot.changed_contents.get(&file.path)
        else {
            continue;
        };
        let order: Vec<_> = sections.iter().map(|s| s.key.clone()).collect();
        if record.section_orders.get(&file.path) != Some(&order) {
            record.section_orders.insert(file.path.clone(), order);
            changed = true;
        }
    }
    changed
}

pub(crate) fn build_synced_snapshot(
    id: SnapshotId,
    worktree_snapshot: WorktreeSnapshot,
    mut record: ReviewRecord,
) -> (ReviewSnapshot, ReviewRecord, bool) {
    let snapshot = build_review_snapshot(id, worktree_snapshot);
    let orders_changed = sync_section_orders(&mut record, &snapshot);
    let orphans_changed = recompute_orphaned_comments_for_snapshot(&mut record, &snapshot);
    (snapshot, record, orders_changed || orphans_changed)
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;
    use crate::review::{
        test_support::{CommentBuilder, SnapshotBuilder, TempWorktree},
        types::{BranchKey, Severity},
    };

    #[test]
    fn split_normalized_lines_then_handles_empty_trailing_newline_and_crlf() {
        assert_eq!(
            split_normalized_lines(&normalize_newlines("")),
            Vec::<&str>::new()
        );
        assert_eq!(split_normalized_lines(&normalize_newlines("\n")), vec![""]);
        assert_eq!(
            split_normalized_lines(&normalize_newlines("a\n")),
            vec!["a"]
        );
        assert_eq!(
            split_normalized_lines(&normalize_newlines("a\nb")),
            vec!["a", "b"]
        );
        assert_eq!(
            split_normalized_lines(&normalize_newlines("a\nb\n")),
            vec!["a", "b"]
        );
        assert_eq!(
            split_normalized_lines(&normalize_newlines("a\r\nb\r\n")),
            vec!["a", "b"]
        );
    }

    #[test]
    fn recompute_orphaned_comments_then_keeps_file_comments_active_on_binary_and_orphans_on_delete()
    {
        let wt = TempWorktree::new("comments-orphan-rules");
        wt.write("lib/a.rs", &[0u8, 1, 2]);
        let snap = build_review_snapshot(
            SnapshotId::new(1),
            SnapshotBuilder::new()
                .tracked(["lib/a.rs"])
                .modified("lib/a.rs")
                .build(wt.root()),
        );
        let mut record = ReviewRecord::new(&snap.worktree, snap.branch.clone());
        record.comments = vec![
            CommentBuilder::new("01")
                .severity(Severity::Blocker)
                .published("a".repeat(40))
                .body("file note")
                .file("lib/a.rs")
                .build(),
            CommentBuilder::new("02")
                .severity(Severity::Question)
                .published("a".repeat(40))
                .body("line note")
                .lines("lib/a.rs", 1, 1)
                .anchor_hash(&hash_sha256_hex("fn x() {}"))
                .snippet("fn x() {}")
                .build(),
        ];

        assert!(recompute_orphaned_comments_for_snapshot(&mut record, &snap));
        assert!(!record.comments[0].orphaned);
        assert!(record.comments[1].orphaned);

        let deleted_snap = build_review_snapshot(
            SnapshotId::new(2),
            SnapshotBuilder::new()
                .head_sha("b".repeat(40))
                .tracked(["lib/a.rs"])
                .deleted("lib/a.rs")
                .build(wt.root()),
        );
        assert!(recompute_orphaned_comments_for_snapshot(
            &mut record,
            &deleted_snap
        ));
        assert!(record.comments[0].orphaned);
        assert!(record.comments[1].orphaned);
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
        let untracked = HashSet::new();
        let scope = ContainedScope {
            worktree: wt.root(),
            tracked_paths: &tracked,
            visible_untracked_paths: &untracked,
        };
        let (_orders, overrides) = evaluate_record_for_offline_export(scope, &record);

        assert_eq!(overrides.get("01"), Some(&false));
        assert_eq!(overrides.get("02"), Some(&true));
    }
}
