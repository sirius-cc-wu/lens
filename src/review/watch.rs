use std::{
    collections::HashMap,
    fs,
    path::Path,
    sync::Arc,
    time::{Duration, SystemTime},
};

use tokio::{sync::watch, time::Instant};

use super::{
    snapshot::{build_review_snapshot, CachedFileEntry, ReviewSnapshot},
    state::{PollContext, ReviewAppState, ReviewEvent},
    types::{BranchKey, CommitSha, FileStatus},
    WorktreeSnapshot,
};

pub(crate) const POLL_INTERVAL: Duration = Duration::from_millis(500);
pub(crate) const COALESCE_WINDOW: Duration = Duration::from_millis(250);
pub(crate) const MAX_COALESCE_DELAY: Duration = Duration::from_millis(1000);

#[derive(Clone, Copy, Debug)]
pub(crate) struct WatchConfig {
    pub(crate) poll_interval: Duration,
    pub(crate) coalesce_window: Duration,
    pub(crate) max_coalesce_delay: Duration,
}

impl Default for WatchConfig {
    fn default() -> Self {
        Self {
            poll_interval: POLL_INTERVAL,
            coalesce_window: COALESCE_WINDOW,
            max_coalesce_delay: MAX_COALESCE_DELAY,
        }
    }
}

type FileMeta = Option<(u64, Option<SystemTime>)>;

#[derive(Clone, Debug, Eq, PartialEq)]
struct WorktreeFingerprint {
    branch: BranchKey,
    head_sha: CommitSha,
    merge_base: CommitSha,
    changed_statuses: Vec<(String, FileStatus)>,
    changed_metadata: Vec<(String, FileMeta)>,
    viewed_metadata: HashMap<String, FileMeta>,
}

impl WorktreeFingerprint {
    fn has_change_from(&self, previous: &Self) -> bool {
        if self.branch != previous.branch
            || self.head_sha != previous.head_sha
            || self.merge_base != previous.merge_base
            || self.changed_statuses != previous.changed_statuses
            || self.changed_metadata != previous.changed_metadata
        {
            return true;
        }
        self.viewed_metadata.iter().any(|(path, meta)| {
            previous
                .viewed_metadata
                .get(path)
                .is_some_and(|prev_meta| prev_meta != meta)
        })
    }

    fn merge_viewed_metadata(&mut self, incoming: HashMap<String, FileMeta>) {
        for (path, meta) in incoming {
            self.viewed_metadata.entry(path).or_insert(meta);
        }
    }
}

enum PollOutcome {
    Changed {
        poll_ctx: PollContext,
        ws: Box<WorktreeSnapshot>,
        fp: WorktreeFingerprint,
    },
    Unchanged {
        viewed_metadata: HashMap<String, FileMeta>,
    },
    BranchFrozen,
    TransientError,
}

fn partition_changed_paths(
    snapshot: &[super::types::ChangedFile],
) -> (Vec<(String, FileStatus)>, Vec<String>) {
    let mut changed_statuses: Vec<(String, FileStatus)> = snapshot
        .iter()
        .map(|f| (f.path.clone(), f.status.clone()))
        .collect();
    changed_statuses.sort_by(|a, b| a.0.cmp(&b.0));
    let changed_targets: Vec<String> = snapshot
        .iter()
        .filter(|f| !matches!(f.status, FileStatus::Deleted))
        .map(|f| f.path.clone())
        .collect();
    (changed_statuses, changed_targets)
}

fn stat_paths(root: &Path, mut paths: Vec<String>) -> Vec<(String, FileMeta)> {
    paths.sort();
    paths.dedup();
    paths
        .into_iter()
        .map(|rel| {
            let meta = fs::symlink_metadata(root.join(&rel))
                .ok()
                .map(|m| (m.len(), m.modified().ok()));
            (rel, meta)
        })
        .collect()
}

async fn compute_fingerprint(
    worktree_snapshot: &WorktreeSnapshot,
    viewed_paths: Vec<String>,
) -> WorktreeFingerprint {
    let (changed_statuses, changed_targets) =
        partition_changed_paths(&worktree_snapshot.changed_files);
    let root = worktree_snapshot.worktree.as_path().to_path_buf();
    let (changed_metadata, viewed_metadata) = tokio::task::spawn_blocking(move || {
        let changed = stat_paths(&root, changed_targets);
        let viewed = stat_paths(&root, viewed_paths).into_iter().collect();
        (changed, viewed)
    })
    .await
    .unwrap_or_default();
    WorktreeFingerprint {
        branch: worktree_snapshot.branch.clone(),
        head_sha: worktree_snapshot.head_sha.clone(),
        merge_base: worktree_snapshot.merge_base.clone(),
        changed_statuses,
        changed_metadata,
        viewed_metadata,
    }
}

fn build_fingerprint_from_snapshot(
    snapshot: &ReviewSnapshot,
    viewed_paths: Vec<String>,
) -> WorktreeFingerprint {
    let (changed_statuses, changed_targets) = partition_changed_paths(&snapshot.changed_files);
    let changed_metadata = stat_paths(snapshot.worktree.as_path(), changed_targets);
    let viewed_metadata = stat_paths(snapshot.worktree.as_path(), viewed_paths)
        .into_iter()
        .collect();
    WorktreeFingerprint {
        branch: snapshot.branch.clone(),
        head_sha: snapshot.head_sha.clone(),
        merge_base: snapshot.merge_base.clone(),
        changed_statuses,
        changed_metadata,
        viewed_metadata,
    }
}

fn count_changed_files_delta(prev: &ReviewSnapshot, next: &ReviewSnapshot) -> usize {
    let mut all_paths: HashMap<&str, &FileStatus> = prev
        .changed_files
        .iter()
        .map(|file| (file.path.as_str(), &file.status))
        .collect();
    let mut changed = 0usize;
    for file in &next.changed_files {
        match all_paths.remove(file.path.as_str()) {
            None => changed += 1,
            Some(prev_status) if prev_status != &file.status => changed += 1,
            Some(_) => {
                let prev_rev = prev
                    .changed_contents
                    .get(&file.path)
                    .and_then(CachedFileEntry::revision);
                let next_rev = next
                    .changed_contents
                    .get(&file.path)
                    .and_then(CachedFileEntry::revision);
                if prev_rev != next_rev || sections_differ(prev, next, &file.path) {
                    changed += 1;
                }
            }
        }
    }
    changed + all_paths.len()
}

fn sections_differ(prev: &ReviewSnapshot, next: &ReviewSnapshot, path: &str) -> bool {
    let prev_sections = match prev.changed_contents.get(path) {
        Some(CachedFileEntry::Text {
            sections: Some(sections),
            ..
        }) => Some(sections),
        _ => None,
    };
    let next_sections = match next.changed_contents.get(path) {
        Some(CachedFileEntry::Text {
            sections: Some(sections),
            ..
        }) => Some(sections),
        _ => None,
    };
    match (prev_sections, next_sections) {
        (Some(a), Some(b)) => {
            a.len() != b.len()
                || a.iter()
                    .zip(b.iter())
                    .any(|(sa, sb)| sa.key_id != sb.key_id || sa.hash != sb.hash)
        }
        (None, None) => false,
        _ => true,
    }
}

fn count_updated_sections(prev: &ReviewSnapshot, next: &ReviewSnapshot) -> usize {
    let mut count = 0usize;
    for file in &next.changed_files {
        if matches!(file.status, FileStatus::Deleted) {
            continue;
        }
        let Some(CachedFileEntry::Text {
            sections: Some(next_sections),
            ..
        }) = next.changed_contents.get(&file.path)
        else {
            continue;
        };
        let prev_sections = match prev.changed_contents.get(&file.path) {
            Some(CachedFileEntry::Text {
                sections: Some(sections),
                ..
            }) => Some(sections),
            _ => None,
        };
        for sec in next_sections {
            let prev_hash = prev_sections
                .and_then(|list| list.iter().find(|s| s.key_id == sec.key_id))
                .map(|s| s.hash.as_str());
            if prev_hash != Some(sec.hash.as_str()) {
                count += 1;
            }
        }
    }
    count
}

async fn sleep_or_shutdown(duration: Duration, shutdown_rx: &mut watch::Receiver<bool>) -> bool {
    if *shutdown_rx.borrow() {
        return true;
    }
    tokio::select! {
        biased;
        changed = shutdown_rx.changed() => changed.is_err() || *shutdown_rx.borrow(),
        () = tokio::time::sleep(duration) => false,
    }
}

async fn poll_worktree_once(
    state: &ReviewAppState,
    last_fingerprint: &WorktreeFingerprint,
    poll_ctx: PollContext,
) -> PollOutcome {
    if let Ok(live_branch) = state.git.current_branch(state.worktree.as_path()).await {
        if live_branch != poll_ctx.active_branch {
            state.freeze_branch(poll_ctx.generation, live_branch);
            return PollOutcome::BranchFrozen;
        }
    }
    if poll_ctx.branch_frozen {
        return PollOutcome::BranchFrozen;
    }
    let Ok(ws) = state
        .git
        .inspect_worktree(
            state.worktree.as_path(),
            None,
            state.explicit_base.as_deref(),
        )
        .await
    else {
        return PollOutcome::TransientError;
    };
    if ws.branch != poll_ctx.active_branch {
        state.freeze_branch(poll_ctx.generation, ws.branch);
        return PollOutcome::BranchFrozen;
    }
    let fp = compute_fingerprint(&ws, poll_ctx.viewed_paths.clone()).await;
    if !fp.has_change_from(last_fingerprint) {
        return PollOutcome::Unchanged {
            viewed_metadata: fp.viewed_metadata,
        };
    }
    PollOutcome::Changed {
        poll_ctx,
        ws: Box::new(ws),
        fp,
    }
}

async fn coalesce_pending_changes(
    state: &ReviewAppState,
    config: WatchConfig,
    shutdown_rx: &mut watch::Receiver<bool>,
    initial_ctx: &PollContext,
    mut pending_ws: WorktreeSnapshot,
    mut pending_fp: WorktreeFingerprint,
) -> Option<WorktreeSnapshot> {
    let first_change_at = Instant::now();
    let mut last_change_at = first_change_at;
    loop {
        let since_first = first_change_at.elapsed();
        let since_last = last_change_at.elapsed();
        if since_first >= config.max_coalesce_delay || since_last >= config.coalesce_window {
            return Some(pending_ws);
        }
        let remaining_quiet = config.coalesce_window.saturating_sub(since_last);
        let remaining_max = config.max_coalesce_delay.saturating_sub(since_first);
        let wait = remaining_quiet.min(remaining_max).min(config.poll_interval);
        if sleep_or_shutdown(wait, shutdown_rx).await {
            return None;
        }
        let recheck = state.read_poll_context();
        if recheck.generation != initial_ctx.generation || recheck.branch_frozen {
            return None;
        }
        match poll_worktree_once(state, &pending_fp, recheck).await {
            PollOutcome::Changed { ws, fp, .. } => {
                pending_ws = *ws;
                pending_fp = fp;
                last_change_at = Instant::now();
            }
            PollOutcome::Unchanged { viewed_metadata } => {
                pending_fp.merge_viewed_metadata(viewed_metadata);
            }
            PollOutcome::BranchFrozen => return None,
            PollOutcome::TransientError => {}
        }
    }
}

async fn commit_snapshot_update(
    state: &ReviewAppState,
    expected_gen: u64,
    pending_ws: WorktreeSnapshot,
) -> Option<WorktreeFingerprint> {
    let new_id = state.allocate_snapshot_id();
    let (new_snapshot, fp) = tokio::task::spawn_blocking(move || {
        let snapshot = build_review_snapshot(new_id, pending_ws);
        let fp = build_fingerprint_from_snapshot(&snapshot, Vec::new());
        (snapshot, fp)
    })
    .await
    .ok()?;
    let committed = state
        .commit_coalesced_snapshot(expected_gen, new_snapshot, |prev, next| {
            let head_changed = prev.head_sha != next.head_sha;
            let changed_file_count = count_changed_files_delta(prev, next);
            let updated_section_count = count_updated_sections(prev, next);
            ReviewEvent::WorktreeUpdated {
                snapshot_id: next.id.get(),
                head_sha: next.head_sha.as_str().to_owned(),
                short_head: next.head_sha.short().to_owned(),
                head_changed,
                changed_file_count,
                updated_section_count,
            }
        })
        .await;
    committed.then_some(fp)
}

async fn snapshot_fingerprint(
    state: &ReviewAppState,
    viewed_paths: Vec<String>,
) -> WorktreeFingerprint {
    let head = state.head_snapshot();
    tokio::task::spawn_blocking(move || build_fingerprint_from_snapshot(&head, viewed_paths))
        .await
        .expect("fingerprint task should succeed")
}

pub(crate) async fn run_watcher(
    state: Arc<ReviewAppState>,
    config: WatchConfig,
    mut shutdown_rx: watch::Receiver<bool>,
) {
    let initial_ctx = state.read_poll_context();
    let mut last_generation = initial_ctx.generation;
    let mut last_fingerprint = snapshot_fingerprint(&state, initial_ctx.viewed_paths).await;

    loop {
        if sleep_or_shutdown(config.poll_interval, &mut shutdown_rx).await {
            return;
        }
        let poll_ctx = state.read_poll_context();
        if poll_ctx.generation != last_generation {
            last_generation = poll_ctx.generation;
            last_fingerprint = snapshot_fingerprint(&state, poll_ctx.viewed_paths.clone()).await;
        }
        match poll_worktree_once(&state, &last_fingerprint, poll_ctx).await {
            PollOutcome::Unchanged { viewed_metadata } => {
                last_fingerprint.merge_viewed_metadata(viewed_metadata);
            }
            PollOutcome::BranchFrozen | PollOutcome::TransientError => {}
            PollOutcome::Changed { poll_ctx, ws, fp } => {
                let Some(pending_ws) =
                    coalesce_pending_changes(&state, config, &mut shutdown_rx, &poll_ctx, *ws, fp)
                        .await
                else {
                    if *shutdown_rx.borrow() {
                        return;
                    }
                    continue;
                };
                if let Some(committed_fp) =
                    commit_snapshot_update(&state, poll_ctx.generation, pending_ws).await
                {
                    last_fingerprint = committed_fp;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{sync::Arc, time::Duration};

    use axum::http::StatusCode;
    use tokio::sync::Notify;

    use super::{run_watcher, WatchConfig};
    use crate::review::{
        state::ReviewEvent,
        test_support::{ConfigurableGit, ReviewTestHarness, SnapshotBuilder, TempWorktree},
        types::BranchKey,
    };

    #[tokio::test(start_paused = true)]
    async fn watcher_coalescing_five_rapid_saves_then_emits_single_worktree_updated_event() {
        let wt = TempWorktree::new("watcher-coalesce");
        wt.write("docs/spec.md", b"# One\nSave 0\n# Two\nStatic\n");
        let ws = SnapshotBuilder::new()
            .tracked(["docs/spec.md"])
            .modified("docs/spec.md")
            .build(wt.root());
        let poll_notify = Arc::new(Notify::new());
        let harness = ReviewTestHarness::with_git(
            ws.clone(),
            ConfigurableGit::new(ws).with_poll_observer(poll_notify.clone()),
        );
        let mut rx = harness.state().subscribe_events();
        let watcher = tokio::spawn(run_watcher(
            harness.state().clone(),
            WatchConfig {
                poll_interval: Duration::from_millis(20),
                coalesce_window: Duration::from_millis(160),
                max_coalesce_delay: Duration::from_millis(500),
            },
            harness.shutdown_rx(),
        ));

        poll_notify.notified().await;
        assert!(rx.try_recv().is_err());

        for save in 1..=5 {
            wt.write(
                "docs/spec.md",
                format!("# One\nSave {save} {}\n# Two\nStatic\n", "x".repeat(save)).as_bytes(),
            );
            poll_notify.notified().await;
            poll_notify.notified().await;
            assert!(rx.try_recv().is_err());
        }

        for _ in 0..5 {
            poll_notify.notified().await;
            assert!(rx.try_recv().is_err());
        }

        tokio::time::advance(Duration::from_millis(160)).await;
        let event = rx.recv().await.expect("broadcast channel should stay open");
        assert!(matches!(
            event,
            ReviewEvent::WorktreeUpdated {
                snapshot_id: 2,
                changed_file_count: 1,
                updated_section_count: 1,
                head_changed: false,
                ..
            }
        ));

        for _ in 0..10 {
            tokio::time::advance(Duration::from_millis(20)).await;
            poll_notify.notified().await;
            assert!(rx.try_recv().is_err());
        }

        harness.shutdown();
        let _ = watcher.await;
    }

    #[tokio::test(start_paused = true)]
    async fn branch_switch_then_freezes_and_context_reload_preserves_state_on_base_incompatible() {
        let wt = TempWorktree::new("branch-switch");
        wt.write("docs/a.md", b"# Alpha\nBody\n");
        wt.write("docs/b.md", b"# Beta\nBody\n");
        let feat_a = SnapshotBuilder::new()
            .branch("refs/heads/feat-a")
            .tracked(["docs/a.md"])
            .modified("docs/a.md")
            .build(wt.root());
        let harness = ReviewTestHarness::new(feat_a);
        let mut rx = harness.state().subscribe_events();
        let watcher = tokio::spawn(run_watcher(
            harness.state().clone(),
            WatchConfig {
                poll_interval: Duration::from_millis(20),
                coalesce_window: Duration::from_millis(40),
                max_coalesce_delay: Duration::from_millis(100),
            },
            harness.shutdown_rx(),
        ));

        harness
            .git()
            .set_branch_only(BranchKey::named("refs/heads/feat-b").unwrap());
        tokio::time::advance(Duration::from_millis(20)).await;
        let event = rx.recv().await.expect("channel should stay open");
        assert_eq!(
            event,
            ReviewEvent::BranchChanged {
                old_branch: "refs/heads/feat-a".to_owned(),
                new_branch: "refs/heads/feat-b".to_owned(),
            }
        );

        let (status, files_frozen_json) = harness.get_json("/review/files").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(files_frozen_json["branch_frozen"], true);
        assert_eq!(files_frozen_json["pending_branch"], "refs/heads/feat-b");

        harness
            .git()
            .set_inspect_error("Base 'origin/main' shares no common ancestor with HEAD");
        let (status, incomp_json) = harness
            .post_json("/review/context/reload", serde_json::json!({}))
            .await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(incomp_json["error"], "base_incompatible");
        assert_eq!(
            harness.state().head_snapshot().branch.as_str(),
            "refs/heads/feat-a"
        );
        assert!(harness.state().branch_context().0);

        harness.git().set_snapshot(
            SnapshotBuilder::new()
                .branch("refs/heads/feat-b")
                .tracked(["docs/b.md"])
                .added("docs/b.md")
                .build(wt.root()),
        );
        let (status, reloaded_json) = harness
            .post_json("/review/context/reload", serde_json::json!({}))
            .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(reloaded_json["branch"], "refs/heads/feat-b");
        assert_eq!(reloaded_json["branch_frozen"], false);
        assert!(reloaded_json.get("pending_branch").is_none());
        assert_eq!(reloaded_json["snapshot_id"], 2);
        assert_eq!(reloaded_json["specs_and_docs"][0]["path"], "docs/b.md");

        harness.shutdown();
        let _ = watcher.await;
    }

    #[test]
    fn fingerprint_merge_base_change_then_triggers_change_detection() {
        let wt = TempWorktree::new("fp-merge-base");
        let base_ws = SnapshotBuilder::new()
            .merge_base("1".repeat(40))
            .build(wt.root());
        let moved_ws = SnapshotBuilder::new()
            .merge_base("2".repeat(40))
            .build(wt.root());
        let fp_one = super::WorktreeFingerprint {
            branch: base_ws.branch.clone(),
            head_sha: base_ws.head_sha.clone(),
            merge_base: base_ws.merge_base.clone(),
            changed_statuses: Vec::new(),
            changed_metadata: Vec::new(),
            viewed_metadata: std::collections::HashMap::new(),
        };
        let fp_two = super::WorktreeFingerprint {
            branch: moved_ws.branch.clone(),
            head_sha: moved_ws.head_sha.clone(),
            merge_base: moved_ws.merge_base.clone(),
            changed_statuses: Vec::new(),
            changed_metadata: Vec::new(),
            viewed_metadata: std::collections::HashMap::new(),
        };
        assert!(fp_two.has_change_from(&fp_one));
        assert!(!fp_one.has_change_from(&fp_one));
    }
}
