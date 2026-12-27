use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::Path,
    sync::Arc,
};

use indexmap::IndexMap;

use super::{
    containment::{self, ContainedFileResolution, ContainedScope},
    diff::BaseComparison,
    sections::{partition_markdown_sections, MarkdownSection},
    types::{BranchKey, ChangedFile, CommitSha, FileStatus, SectionKey, SnapshotId, WorktreeRoot},
    WorktreeSnapshot,
};
use crate::{
    markdown::Diagram,
    target::{document_kind, DocumentKind},
};

pub(crate) const MAX_RETAINED_SNAPSHOTS: usize = 16;
pub(crate) const MAX_SNAPSHOT_BYTES: usize = 32 * 1024 * 1024;

#[derive(Clone, Debug)]
pub(crate) enum CachedFileEntry {
    Text {
        content: String,
        byte_size: u64,
        revision: String,
        sections: Option<Vec<MarkdownSection>>,
    },
    Oversized {
        byte_size: u64,
        max_allowed: u64,
        revision: String,
    },
    Binary {
        revision: String,
    },
    Deleted,
}

impl CachedFileEntry {
    pub(crate) fn estimated_bytes(&self) -> usize {
        match self {
            Self::Text {
                content,
                revision,
                sections,
                ..
            } => {
                let sections_bytes = sections.as_ref().map_or(0, |list| {
                    list.iter()
                        .map(|sec| {
                            sec.key_id.len()
                                + sec.title.len()
                                + sec.hash.len()
                                + sec.snippet.len()
                                + sec.key.heading_path.iter().map(String::len).sum::<usize>()
                                + 64
                        })
                        .sum()
                });
                content.len() + revision.len() + sections_bytes
            }
            Self::Oversized { revision, .. } => revision.len() + 32,
            Self::Binary { revision } => revision.len() + 16,
            Self::Deleted => 8,
        }
    }

    pub(crate) fn revision(&self) -> Option<&str> {
        match self {
            Self::Text { revision, .. }
            | Self::Oversized { revision, .. }
            | Self::Binary { revision } => Some(revision.as_str()),
            Self::Deleted => None,
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct ReviewSnapshot {
    pub(crate) id: SnapshotId,
    pub(crate) worktree: WorktreeRoot,
    pub(crate) branch: BranchKey,
    pub(crate) base: String,
    pub(crate) merge_base: CommitSha,
    pub(crate) head_sha: CommitSha,
    pub(crate) tracked_paths: HashSet<String>,
    pub(crate) visible_untracked_paths: HashSet<String>,
    pub(crate) changed_files: Vec<ChangedFile>,
    pub(crate) changed_lookup: HashMap<String, FileStatus>,
    pub(crate) deleted_paths: HashSet<String>,
    pub(crate) changed_contents: HashMap<String, CachedFileEntry>,
    pub(crate) total_bytes: usize,
}

impl ReviewSnapshot {
    pub(crate) fn contained_scope(&self) -> ContainedScope<'_> {
        ContainedScope {
            worktree: &self.worktree,
            tracked_paths: &self.tracked_paths,
            visible_untracked_paths: &self.visible_untracked_paths,
        }
    }
}

pub(crate) fn load_cached_file_entry(
    scope: ContainedScope<'_>,
    relative_path: &str,
) -> Option<CachedFileEntry> {
    match containment::open_and_read_contained(scope, relative_path) {
        ContainedFileResolution::Text {
            path,
            content,
            byte_size,
            revision,
        } => {
            let sections = matches!(
                document_kind(Path::new(&path)),
                Some(DocumentKind::Markdown)
            )
            .then(|| partition_markdown_sections(&content));
            Some(CachedFileEntry::Text {
                content,
                byte_size,
                revision,
                sections,
            })
        }
        ContainedFileResolution::Oversized {
            byte_size,
            max_allowed,
            revision,
            ..
        } => Some(CachedFileEntry::Oversized {
            byte_size,
            max_allowed,
            revision,
        }),
        ContainedFileResolution::Binary { revision, .. } => {
            Some(CachedFileEntry::Binary { revision })
        }
        ContainedFileResolution::NotFoundOrUnauthorized
        | ContainedFileResolution::UnreadableExisting => None,
    }
}

pub(crate) fn build_review_snapshot(
    id: SnapshotId,
    worktree_snapshot: WorktreeSnapshot,
) -> ReviewSnapshot {
    let mut changed_lookup = HashMap::with_capacity(worktree_snapshot.changed_files.len());
    let mut deleted_paths = HashSet::new();
    let mut changed_contents = HashMap::with_capacity(worktree_snapshot.changed_files.len());
    let mut total_bytes = 0usize;
    let scope = ContainedScope {
        worktree: &worktree_snapshot.worktree,
        tracked_paths: &worktree_snapshot.tracked_paths,
        visible_untracked_paths: &worktree_snapshot.visible_untracked_paths,
    };

    for file in &worktree_snapshot.changed_files {
        changed_lookup.insert(file.path.clone(), file.status.clone());
        if matches!(file.status, FileStatus::Deleted) {
            deleted_paths.insert(file.path.clone());
            let entry = CachedFileEntry::Deleted;
            total_bytes += file.path.len() + entry.estimated_bytes();
            changed_contents.insert(file.path.clone(), entry);
            continue;
        }
        if let Some(entry) = load_cached_file_entry(scope, &file.path) {
            total_bytes += file.path.len() + entry.estimated_bytes();
            changed_contents.insert(file.path.clone(), entry);
        }
    }

    ReviewSnapshot {
        id,
        worktree: worktree_snapshot.worktree,
        branch: worktree_snapshot.branch,
        base: worktree_snapshot.base,
        merge_base: worktree_snapshot.merge_base,
        head_sha: worktree_snapshot.head_sha,
        tracked_paths: worktree_snapshot.tracked_paths,
        visible_untracked_paths: worktree_snapshot.visible_untracked_paths,
        changed_files: worktree_snapshot.changed_files,
        changed_lookup,
        deleted_paths,
        changed_contents,
        total_bytes,
    }
}

pub(crate) struct SnapshotCache {
    snapshots: IndexMap<SnapshotId, Arc<ReviewSnapshot>>,
    viewed_files: HashMap<SnapshotId, IndexMap<String, CachedFileEntry>>,
    base_comparisons: HashMap<SnapshotId, IndexMap<String, BaseComparison>>,
    diagrams: HashMap<SnapshotId, HashMap<String, Diagram>>,
    head_id: SnapshotId,
    next_id: u64,
    total_bytes: usize,
}

impl SnapshotCache {
    pub(crate) fn new(initial: ReviewSnapshot) -> Self {
        let head_id = initial.id;
        let next_id = head_id.get().saturating_add(1);
        let total_bytes = initial.total_bytes;
        let mut snapshots = IndexMap::new();
        snapshots.insert(head_id, Arc::new(initial));
        Self {
            snapshots,
            viewed_files: HashMap::new(),
            base_comparisons: HashMap::new(),
            diagrams: HashMap::new(),
            head_id,
            next_id,
            total_bytes,
        }
    }

    pub(crate) fn allocate_id(&mut self) -> SnapshotId {
        let id = SnapshotId::new(self.next_id);
        self.next_id = self.next_id.saturating_add(1);
        id
    }

    pub(crate) fn head_id(&self) -> SnapshotId {
        self.head_id
    }

    pub(crate) fn head(&self) -> Arc<ReviewSnapshot> {
        self.snapshots
            .get(&self.head_id)
            .cloned()
            .expect("snapshot cache must always retain its active head snapshot")
    }

    pub(crate) fn get_for_branch(
        &self,
        id: SnapshotId,
        branch: &BranchKey,
    ) -> Option<Arc<ReviewSnapshot>> {
        self.snapshots
            .get(&id)
            .filter(|s| &s.branch == branch)
            .cloned()
    }

    pub(crate) fn file_entry(&self, id: SnapshotId, path: &str) -> Option<CachedFileEntry> {
        let snapshot = self.snapshots.get(&id)?;
        snapshot
            .changed_contents
            .get(path)
            .or_else(|| self.viewed_files.get(&id)?.get(path))
            .cloned()
    }

    pub(crate) fn viewed_paths(&self, id: SnapshotId) -> Vec<String> {
        self.viewed_files
            .get(&id)
            .map(|entries| entries.keys().cloned().collect())
            .unwrap_or_default()
    }

    pub(crate) fn diagram(&self, id: SnapshotId, key: &str) -> Option<Diagram> {
        self.diagrams.get(&id)?.get(key).cloned()
    }

    pub(crate) fn base_comparison(
        &self,
        id: SnapshotId,
        branch: &BranchKey,
        path: &str,
    ) -> Option<BaseComparison> {
        self.snapshots
            .get(&id)
            .filter(|snapshot| &snapshot.branch == branch)?;
        self.base_comparisons.get(&id)?.get(path).cloned()
    }

    pub(crate) fn section_orders_for(&self, id: SnapshotId) -> BTreeMap<String, Vec<SectionKey>> {
        let mut orders = BTreeMap::new();
        let Some(snapshot) = self.snapshots.get(&id) else {
            return orders;
        };
        let viewed = self
            .viewed_files
            .get(&id)
            .into_iter()
            .flat_map(IndexMap::iter);
        for (path, entry) in snapshot.changed_contents.iter().chain(viewed) {
            if let CachedFileEntry::Text {
                sections: Some(sections),
                ..
            } = entry
            {
                orders.insert(
                    path.clone(),
                    sections.iter().map(|section| section.key.clone()).collect(),
                );
            }
        }
        orders
    }

    pub(crate) fn insert(&mut self, snapshot: ReviewSnapshot) {
        let id = snapshot.id;
        self.next_id = self.next_id.max(id.get().saturating_add(1));
        self.remove_snapshot_entries(id);
        self.total_bytes = self.total_bytes.saturating_add(snapshot.total_bytes);
        self.snapshots.insert(id, Arc::new(snapshot));
        self.head_id = id;
        self.evict_if_needed();
    }

    pub(crate) fn cache_viewed_file_on_head(&mut self, path: String, entry: CachedFileEntry) {
        if self.head().changed_contents.contains_key(&path) {
            return;
        }
        let head_id = self.head_id;
        if let Some(entries) = self.viewed_files.get_mut(&head_id) {
            if let Some(prev) = entries.shift_remove(&path) {
                let removed = path.len() + prev.estimated_bytes();
                self.total_bytes = self.total_bytes.saturating_sub(removed);
            }
        }
        let added = path.len() + entry.estimated_bytes();
        while self.total_bytes.saturating_add(added) > MAX_SNAPSHOT_BYTES {
            if self.evict_oldest_base_comparison() {
                continue;
            }
            if self.evict_oldest_viewed_file() {
                continue;
            }
            if self.evict_oldest_non_head_snapshot(None) {
                continue;
            }
            break;
        }
        if self.total_bytes.saturating_add(added) > MAX_SNAPSHOT_BYTES {
            return;
        }
        self.viewed_files
            .entry(head_id)
            .or_default()
            .insert(path, entry);
        self.total_bytes = self.total_bytes.saturating_add(added);
    }

    pub(crate) fn store_base_comparison(
        &mut self,
        id: SnapshotId,
        branch: &BranchKey,
        path: String,
        comparison: BaseComparison,
    ) -> bool {
        if !self
            .snapshots
            .get(&id)
            .is_some_and(|snapshot| &snapshot.branch == branch)
        {
            return false;
        }
        if let Some(entries) = self.base_comparisons.get_mut(&id) {
            if let Some(prev) = entries.shift_remove(&path) {
                let removed = path.len() + prev.estimated_bytes();
                self.total_bytes = self.total_bytes.saturating_sub(removed);
            }
        }
        let added = path.len() + comparison.estimated_bytes();
        while self.total_bytes.saturating_add(added) > MAX_SNAPSHOT_BYTES {
            if self.evict_oldest_base_comparison() {
                continue;
            }
            if self.evict_oldest_viewed_file() {
                continue;
            }
            if self.evict_oldest_non_head_snapshot(Some(id)) {
                continue;
            }
            break;
        }
        if self.total_bytes.saturating_add(added) > MAX_SNAPSHOT_BYTES {
            return false;
        }
        self.base_comparisons
            .entry(id)
            .or_default()
            .insert(path, comparison);
        self.total_bytes = self.total_bytes.saturating_add(added);
        true
    }

    pub(crate) fn store_diagram_for_branch(
        &mut self,
        id: SnapshotId,
        branch: &BranchKey,
        key: String,
        diagram: Diagram,
    ) -> bool {
        if !self
            .snapshots
            .get(&id)
            .is_some_and(|snapshot| &snapshot.branch == branch)
        {
            return false;
        }
        let map = self.diagrams.entry(id).or_default();
        if map
            .get(&key)
            .is_some_and(|prev| prev.source == diagram.source)
        {
            return true;
        }
        let added = key.len() + diagram.source.len();
        let removed = map
            .insert(key.clone(), diagram)
            .map_or(0, |prev| key.len() + prev.source.len());
        self.total_bytes = self
            .total_bytes
            .saturating_sub(removed)
            .saturating_add(added);
        self.evict_for_diagram_store(id);
        true
    }

    pub(crate) fn clear_and_reset(&mut self, new_head: ReviewSnapshot) {
        let id = new_head.id;
        self.next_id = self.next_id.max(id.get().saturating_add(1));
        self.total_bytes = new_head.total_bytes;
        self.head_id = id;
        self.snapshots.clear();
        self.viewed_files.clear();
        self.base_comparisons.clear();
        self.diagrams.clear();
        self.snapshots.insert(id, Arc::new(new_head));
    }

    fn remove_snapshot_entries(&mut self, id: SnapshotId) -> bool {
        let Some(removed) = self.snapshots.shift_remove(&id) else {
            return false;
        };
        let mut freed = removed.total_bytes;
        if let Some(viewed) = self.viewed_files.remove(&id) {
            for (path, entry) in viewed {
                freed = freed.saturating_add(path.len() + entry.estimated_bytes());
            }
        }
        if let Some(comparisons) = self.base_comparisons.remove(&id) {
            for (path, comparison) in comparisons {
                freed = freed.saturating_add(path.len() + comparison.estimated_bytes());
            }
        }
        if let Some(diagrams) = self.diagrams.remove(&id) {
            for (key, diagram) in diagrams {
                freed = freed.saturating_add(key.len() + diagram.source.len());
            }
        }
        self.total_bytes = self.total_bytes.saturating_sub(freed);
        true
    }

    fn evict_if_needed(&mut self) {
        while self.snapshots.len() > MAX_RETAINED_SNAPSHOTS || self.total_bytes > MAX_SNAPSHOT_BYTES
        {
            if !self.evict_oldest_non_head_snapshot(None) {
                break;
            }
        }
    }

    fn evict_for_diagram_store(&mut self, protected_id: SnapshotId) {
        while self.snapshots.len() > MAX_RETAINED_SNAPSHOTS {
            if !self.evict_oldest_non_head_snapshot(Some(protected_id)) {
                break;
            }
        }
        while self.total_bytes > MAX_SNAPSHOT_BYTES {
            if self.evict_oldest_base_comparison() {
                continue;
            }
            if self.evict_oldest_viewed_file() {
                continue;
            }
            if !self.evict_oldest_non_head_snapshot(Some(protected_id)) {
                break;
            }
        }
    }

    fn evict_oldest_non_head_snapshot(&mut self, protected_id: Option<SnapshotId>) -> bool {
        let victim = self
            .snapshots
            .keys()
            .copied()
            .find(|id| *id != self.head_id && Some(*id) != protected_id);
        match victim {
            Some(victim_id) => self.remove_snapshot_entries(victim_id),
            None => false,
        }
    }

    fn evict_oldest_base_comparison(&mut self) -> bool {
        let ids: Vec<SnapshotId> = self.snapshots.keys().copied().collect();
        for id in ids {
            if let Some(entries) = self.base_comparisons.get_mut(&id) {
                if let Some((path, comparison)) = entries.shift_remove_index(0) {
                    let removed = path.len() + comparison.estimated_bytes();
                    self.total_bytes = self.total_bytes.saturating_sub(removed);
                    return true;
                }
            }
        }
        false
    }

    fn evict_oldest_viewed_file(&mut self) -> bool {
        let ids: Vec<SnapshotId> = self.snapshots.keys().copied().collect();
        for id in ids {
            if let Some(entries) = self.viewed_files.get_mut(&id) {
                if let Some((path, entry)) = entries.shift_remove_index(0) {
                    let removed = path.len() + entry.estimated_bytes();
                    self.total_bytes = self.total_bytes.saturating_sub(removed);
                    return true;
                }
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synthetic_snapshot(
        id: u64,
        branch: &str,
        file_name: &str,
        content_len: usize,
    ) -> ReviewSnapshot {
        let worktree = WorktreeRoot::new(std::env::temp_dir()).unwrap();
        let entry = CachedFileEntry::Text {
            content: "x".repeat(content_len),
            byte_size: content_len as u64,
            revision: "rev1".to_owned(),
            sections: None,
        };
        let total_bytes = file_name.len() + entry.estimated_bytes();
        let mut changed_contents = HashMap::new();
        changed_contents.insert(file_name.to_owned(), entry);
        ReviewSnapshot {
            id: SnapshotId::new(id),
            worktree,
            branch: BranchKey::named(branch).unwrap(),
            base: "origin/main".to_owned(),
            merge_base: CommitSha::new("0".repeat(40)).unwrap(),
            head_sha: CommitSha::new("a".repeat(40)).unwrap(),
            tracked_paths: HashSet::from([file_name.to_owned()]),
            visible_untracked_paths: HashSet::new(),
            changed_files: vec![ChangedFile {
                path: file_name.to_owned(),
                status: FileStatus::Modified,
            }],
            changed_lookup: HashMap::from([(file_name.to_owned(), FileStatus::Modified)]),
            deleted_paths: HashSet::new(),
            changed_contents,
            total_bytes,
        }
    }

    #[test]
    fn inserting_beyond_max_retained_snapshots_then_evicts_oldest_and_keeps_head() {
        let mut cache = SnapshotCache::new(synthetic_snapshot(1, "refs/heads/main", "a.rs", 16));
        for id in 2..=(MAX_RETAINED_SNAPSHOTS as u64 + 1) {
            cache.insert(synthetic_snapshot(id, "refs/heads/main", "a.rs", 16));
        }
        assert_eq!(cache.snapshots.len(), MAX_RETAINED_SNAPSHOTS);
        let branch = BranchKey::named("refs/heads/main").unwrap();
        assert!(cache.get_for_branch(SnapshotId::new(1), &branch).is_none());
        assert!(cache.get_for_branch(SnapshotId::new(2), &branch).is_some());
        assert_eq!(
            cache.head_id(),
            SnapshotId::new(MAX_RETAINED_SNAPSHOTS as u64 + 1)
        );
    }

    #[test]
    fn byte_budget_eviction_then_evicts_oldest_without_evicting_active_head() {
        let chunk = 12 * 1024 * 1024;
        let mut cache = SnapshotCache::new(synthetic_snapshot(1, "refs/heads/main", "a.rs", chunk));
        cache.insert(synthetic_snapshot(2, "refs/heads/main", "a.rs", chunk));
        cache.insert(synthetic_snapshot(3, "refs/heads/main", "a.rs", chunk));
        let branch = BranchKey::named("refs/heads/main").unwrap();
        assert!(cache.get_for_branch(SnapshotId::new(1), &branch).is_none());
        assert!(cache.get_for_branch(SnapshotId::new(2), &branch).is_some());
        assert!(cache.get_for_branch(SnapshotId::new(3), &branch).is_some());

        let oversized_head =
            synthetic_snapshot(4, "refs/heads/main", "huge.rs", MAX_SNAPSHOT_BYTES + 1024);
        cache.insert(oversized_head);
        assert_eq!(cache.snapshots.len(), 1);
        assert_eq!(cache.head_id(), SnapshotId::new(4));
    }

    #[test]
    fn get_for_branch_then_rejects_mismatched_branch_key() {
        let cache = SnapshotCache::new(synthetic_snapshot(1, "refs/heads/feat-a", "a.rs", 16));
        let feat_a = BranchKey::named("refs/heads/feat-a").unwrap();
        let feat_b = BranchKey::named("refs/heads/feat-b").unwrap();
        assert!(cache.get_for_branch(SnapshotId::new(1), &feat_a).is_some());
        assert!(cache.get_for_branch(SnapshotId::new(1), &feat_b).is_none());
    }

    #[test]
    fn viewed_file_caching_then_evicts_oldest_viewed_entries_before_snapshots() {
        let chunk = 10 * 1024 * 1024;
        let mut cache = SnapshotCache::new(synthetic_snapshot(1, "refs/heads/main", "a.rs", chunk));
        let viewed_one = CachedFileEntry::Text {
            content: "1".repeat(chunk),
            byte_size: chunk as u64,
            revision: "r1".to_owned(),
            sections: None,
        };
        let viewed_two = CachedFileEntry::Text {
            content: "2".repeat(chunk),
            byte_size: chunk as u64,
            revision: "r2".to_owned(),
            sections: None,
        };
        cache.cache_viewed_file_on_head("old.rs".to_owned(), viewed_one);
        cache.cache_viewed_file_on_head("mid.rs".to_owned(), viewed_two);
        cache.insert(synthetic_snapshot(2, "refs/heads/main", "b.rs", 1024));
        let viewed_three = CachedFileEntry::Text {
            content: "3".repeat(chunk),
            byte_size: chunk as u64,
            revision: "r3".to_owned(),
            sections: None,
        };
        cache.cache_viewed_file_on_head("new.rs".to_owned(), viewed_three);
        assert!(cache.file_entry(SnapshotId::new(1), "old.rs").is_none());
        assert!(cache.file_entry(SnapshotId::new(2), "new.rs").is_some());
    }

    #[test]
    fn evicting_snapshot_then_evicts_associated_viewed_files_and_diagrams() {
        let mut cache = SnapshotCache::new(synthetic_snapshot(1, "refs/heads/main", "a.rs", 16));
        let viewed = CachedFileEntry::Text {
            content: "v".repeat(128),
            byte_size: 128,
            revision: "r1".to_owned(),
            sections: None,
        };
        cache.cache_viewed_file_on_head("v.rs".to_owned(), viewed);
        let branch = BranchKey::named("refs/heads/main").unwrap();
        assert!(cache.store_diagram_for_branch(
            SnapshotId::new(1),
            &branch,
            "k1".to_owned(),
            Diagram {
                source: "@startuml\n@enduml".to_owned(),
            },
        ));
        for id in 2..=(MAX_RETAINED_SNAPSHOTS as u64 + 1) {
            cache.insert(synthetic_snapshot(id, "refs/heads/main", "a.rs", 16));
        }
        assert!(!cache.viewed_files.contains_key(&SnapshotId::new(1)));
        assert!(!cache.base_comparisons.contains_key(&SnapshotId::new(1)));
        assert!(!cache.diagrams.contains_key(&SnapshotId::new(1)));
    }

    #[test]
    fn base_comparison_cache_then_accounts_evicts_oldest_and_clears_with_snapshot() {
        use crate::review::diff::{BaseComparison, BaseUnavailableWireReason};

        let branch = BranchKey::named("refs/heads/main").unwrap();
        let mut cache = SnapshotCache::new(synthetic_snapshot(
            1,
            "refs/heads/main",
            "a.rs",
            MAX_SNAPSHOT_BYTES - 2048,
        ));
        let baseline_bytes = cache.total_bytes;
        let first = BaseComparison::Unavailable {
            reason: BaseUnavailableWireReason::Binary,
            message: "1".repeat(800),
        };
        let second = BaseComparison::Unavailable {
            reason: BaseUnavailableWireReason::Binary,
            message: "2".repeat(800),
        };
        let third = BaseComparison::Unavailable {
            reason: BaseUnavailableWireReason::Binary,
            message: "3".repeat(800),
        };
        assert!(cache.store_base_comparison(
            SnapshotId::new(1),
            &branch,
            "one.md".to_owned(),
            first.clone(),
        ));
        assert_eq!(
            cache.total_bytes,
            baseline_bytes + "one.md".len() + first.estimated_bytes()
        );
        assert!(cache.store_base_comparison(
            SnapshotId::new(1),
            &branch,
            "two.md".to_owned(),
            second.clone(),
        ));
        assert!(cache.store_base_comparison(
            SnapshotId::new(1),
            &branch,
            "three.md".to_owned(),
            third.clone(),
        ));
        assert!(cache
            .base_comparison(SnapshotId::new(1), &branch, "one.md")
            .is_none());
        assert!(cache
            .base_comparison(SnapshotId::new(1), &branch, "three.md")
            .is_some());
        let other_branch = BranchKey::named("refs/heads/other").unwrap();
        assert!(!cache.store_base_comparison(
            SnapshotId::new(1),
            &other_branch,
            "mismatched.md".to_owned(),
            first.clone(),
        ));
        assert!(cache
            .base_comparison(SnapshotId::new(1), &other_branch, "three.md")
            .is_none());
        assert!(cache.total_bytes <= MAX_SNAPSHOT_BYTES);

        cache.clear_and_reset(synthetic_snapshot(2, "refs/heads/main", "b.rs", 16));
        assert!(cache.base_comparisons.is_empty());
    }

    #[test]
    fn clear_and_reset_then_keeps_monotonic_next_id() {
        let mut cache = SnapshotCache::new(synthetic_snapshot(1, "refs/heads/feat-a", "a.rs", 16));
        cache.insert(synthetic_snapshot(2, "refs/heads/feat-a", "a.rs", 16));
        let new_id = cache.allocate_id();
        assert_eq!(new_id, SnapshotId::new(3));
        cache.clear_and_reset(synthetic_snapshot(
            new_id.get(),
            "refs/heads/feat-b",
            "b.rs",
            16,
        ));
        assert_eq!(cache.snapshots.len(), 1);
        assert!(cache.viewed_files.is_empty());
        assert!(cache.diagrams.is_empty());
        assert_eq!(cache.head_id(), SnapshotId::new(3));
        assert_eq!(cache.allocate_id(), SnapshotId::new(4));
        assert!(cache
            .get_for_branch(
                SnapshotId::new(1),
                &BranchKey::named("refs/heads/feat-a").unwrap()
            )
            .is_none());
    }

    #[test]
    fn repeated_diagram_inserts_then_keep_total_bytes_constant_and_protect_target_snapshot() {
        let branch = BranchKey::named("refs/heads/main").unwrap();
        let mut cache = SnapshotCache::new(synthetic_snapshot(
            1,
            "refs/heads/main",
            "a.rs",
            MAX_SNAPSHOT_BYTES - 1024,
        ));
        let viewed = CachedFileEntry::Text {
            content: "v".repeat(512),
            byte_size: 512,
            revision: "rev-v".to_owned(),
            sections: None,
        };
        cache.cache_viewed_file_on_head("viewed.rs".to_owned(), viewed);
        cache.insert(synthetic_snapshot(2, "refs/heads/main", "b.rs", 256));

        let key = "0123456789abcdef".to_owned();
        let diagram = Diagram {
            source: "@startuml\nA -> B\n@enduml".to_owned(),
        };
        assert!(cache.store_diagram_for_branch(
            SnapshotId::new(1),
            &branch,
            key.clone(),
            diagram.clone(),
        ));
        let bytes_after_first = cache.total_bytes;

        for _ in 0..5 {
            assert!(cache.store_diagram_for_branch(
                SnapshotId::new(1),
                &branch,
                key.clone(),
                diagram.clone(),
            ));
        }
        assert_eq!(cache.total_bytes, bytes_after_first);

        let larger = Diagram {
            source: "x".repeat(2048),
        };
        assert!(cache.store_diagram_for_branch(
            SnapshotId::new(1),
            &branch,
            key.clone(),
            larger.clone(),
        ));
        assert!(cache.file_entry(SnapshotId::new(1), "viewed.rs").is_none());
        assert_eq!(
            cache.diagram(SnapshotId::new(1), &key).unwrap().source,
            larger.source
        );
    }
}
