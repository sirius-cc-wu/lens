use std::{
    collections::HashMap,
    fs,
    path::Path,
    sync::Arc,
    time::{Duration, SystemTime},
};

use tokio::{sync::watch, time::Instant};

use super::{
    comments,
    snapshot::{build_review_snapshot, CachedFileEntry, ReviewSnapshot},
    state::{ReviewAppState, ReviewEvent},
    types::{BranchKey, CommitSha, FileStatus, ReviewRecord},
    WorktreeSnapshot,
};

pub(crate) const POLL_INTERVAL: Duration = Duration::from_millis(500);
pub(crate) const COALESCE_WINDOW: Duration = Duration::from_millis(250);
pub(crate) const MAX_COALESCE_DELAY: Duration = Duration::from_millis(1000);

type FileMeta = Option<(u64, Option<SystemTime>)>;

#[derive(Clone, Debug, Eq, PartialEq)]
struct WorktreeFingerprint {
    branch: BranchKey,
    head_sha: CommitSha,
    changed_statuses: Vec<(String, FileStatus)>,
    changed_metadata: Vec<(String, FileMeta)>,
    viewed_metadata: HashMap<String, FileMeta>,
}

impl WorktreeFingerprint {
    fn has_change_from(&self, previous: &Self) -> bool {
        if self.branch != previous.branch
            || self.head_sha != previous.head_sha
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
    let mut changed_statuses: Vec<(String, FileStatus)> = worktree_snapshot
        .changed_files
        .iter()
        .map(|f| (f.path.clone(), f.status.clone()))
        .collect();
    changed_statuses.sort_by(|a, b| a.0.cmp(&b.0));

    let changed_targets: Vec<String> = worktree_snapshot
        .changed_files
        .iter()
        .filter(|f| !matches!(f.status, FileStatus::Deleted))
        .map(|f| f.path.clone())
        .collect();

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
        changed_statuses,
        changed_metadata,
        viewed_metadata,
    }
}

fn build_fingerprint_from_snapshot(snapshot: &ReviewSnapshot) -> WorktreeFingerprint {
    let mut changed_statuses: Vec<(String, FileStatus)> = snapshot
        .changed_files
        .iter()
        .map(|f| (f.path.clone(), f.status.clone()))
        .collect();
    changed_statuses.sort_by(|a, b| a.0.cmp(&b.0));
    let changed_targets: Vec<String> = snapshot
        .changed_files
        .iter()
        .filter(|f| !matches!(f.status, FileStatus::Deleted))
        .map(|f| f.path.clone())
        .collect();
    let changed_metadata = stat_paths(snapshot.worktree.as_path(), changed_targets);
    let viewed_metadata = stat_paths(snapshot.worktree.as_path(), snapshot.viewed_paths())
        .into_iter()
        .collect();
    WorktreeFingerprint {
        branch: snapshot.branch.clone(),
        head_sha: snapshot.head_sha.clone(),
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
                    .file_entry(&file.path)
                    .and_then(CachedFileEntry::revision);
                let next_rev = next
                    .file_entry(&file.path)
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
    let prev_sections = match prev.file_entry(path) {
        Some(CachedFileEntry::Text {
            sections: Some(sections),
            ..
        }) => Some(sections),
        _ => None,
    };
    let next_sections = match next.file_entry(path) {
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
        let prev_sections = match prev.file_entry(&file.path) {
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

fn freeze_for_branch_change(state: &ReviewAppState, expected_gen: u64, live_branch: BranchKey) {
    let event = {
        let active_branch = state
            .snapshots
            .read()
            .expect("snapshot cache lock should not poison")
            .head()
            .branch
            .clone();
        let mut ctx = state
            .context
            .write()
            .expect("context state lock should not poison");
        if ctx.generation != expected_gen || live_branch == active_branch {
            return;
        }
        let should_emit = !ctx.branch_frozen || ctx.pending_branch.as_ref() != Some(&live_branch);
        ctx.branch_frozen = true;
        ctx.pending_branch = Some(live_branch.clone());
        should_emit.then(|| ReviewEvent::BranchChanged {
            old_branch: active_branch.to_string(),
            new_branch: live_branch.to_string(),
        })
    };
    if let Some(event) = event {
        let _ = state.events_tx.send(event);
    }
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

struct PollContext {
    generation: u64,
    active_branch: BranchKey,
    viewed_paths: Vec<String>,
    branch_frozen: bool,
}

fn read_poll_context(state: &ReviewAppState) -> PollContext {
    let ctx = state
        .context
        .read()
        .expect("context state lock should not poison");
    let (active_branch, viewed_paths) = {
        let cache = state
            .snapshots
            .read()
            .expect("snapshot cache lock should not poison");
        let head = cache.head();
        (head.branch.clone(), head.viewed_paths())
    };
    PollContext {
        generation: ctx.generation,
        active_branch,
        viewed_paths,
        branch_frozen: ctx.branch_frozen,
    }
}

async fn commit_coalesced_snapshot(
    state: &ReviewAppState,
    expected_gen: u64,
    pending_ws: WorktreeSnapshot,
) -> Option<WorktreeFingerprint> {
    let new_id = state
        .snapshots
        .write()
        .expect("snapshot cache lock should not poison")
        .allocate_id();
    let (new_snapshot, fp) = tokio::task::spawn_blocking(move || {
        let snapshot = build_review_snapshot(new_id, pending_ws);
        let fp = build_fingerprint_from_snapshot(&snapshot);
        (snapshot, fp)
    })
    .await
    .ok()?;

    let event = {
        let _guard = state.record_lock.lock().await;
        let ctx_ok = {
            let ctx = state
                .context
                .read()
                .expect("context state lock should not poison");
            ctx.generation == expected_gen && !ctx.branch_frozen
        };
        if !ctx_ok {
            return None;
        }
        let event = {
            let mut cache = state
                .snapshots
                .write()
                .expect("snapshot cache lock should not poison");
            if cache.head().branch != new_snapshot.branch {
                return None;
            }
            let prev = cache.head();
            let head_changed = prev.head_sha != new_snapshot.head_sha;
            let changed_file_count = count_changed_files_delta(prev, &new_snapshot);
            let updated_section_count = count_updated_sections(prev, &new_snapshot);
            let ev = ReviewEvent::WorktreeUpdated {
                snapshot_id: new_snapshot.id.get(),
                head_sha: new_snapshot.head_sha.as_str().to_owned(),
                short_head: new_snapshot.head_sha.short().to_owned(),
                head_changed,
                changed_file_count,
                updated_section_count,
            };
            cache.insert(new_snapshot.clone());
            ev
        };

        let mut next_record = state
            .record
            .read()
            .expect("record lock should not poison")
            .clone();
        let uncached_paths = comments::collect_uncached_comment_paths(&next_record, &new_snapshot);
        let extra_entries = if uncached_paths.is_empty() {
            HashMap::new()
        } else {
            let snap_for_load = new_snapshot.clone();
            tokio::task::spawn_blocking(move || {
                comments::load_uncached_comment_entries(&snap_for_load, &uncached_paths)
            })
            .await
            .unwrap_or_default()
        };
        let orders_changed = sync_section_orders(&mut next_record, &new_snapshot);
        let orphans_changed = comments::recompute_orphaned_comments_with_extra(
            &mut next_record,
            &new_snapshot,
            &extra_entries,
        );
        if (orders_changed || orphans_changed)
            && state
                .store
                .save(&state.worktree, &next_record)
                .await
                .is_ok()
        {
            *state.record.write().expect("record lock should not poison") = next_record;
        }
        (event, fp)
    };

    let _ = state.events_tx.send(event.0);
    Some(event.1)
}

pub(crate) async fn run_watcher(
    state: Arc<ReviewAppState>,
    config: super::WatchConfig,
    mut shutdown_rx: watch::Receiver<bool>,
) {
    let (mut last_generation, initial_head) = {
        let ctx = state
            .context
            .read()
            .expect("context state lock should not poison");
        let cache = state
            .snapshots
            .read()
            .expect("snapshot cache lock should not poison");
        (ctx.generation, cache.head().clone())
    };
    let mut last_fingerprint =
        tokio::task::spawn_blocking(move || build_fingerprint_from_snapshot(&initial_head))
            .await
            .expect("initial fingerprint task should succeed");

    loop {
        if sleep_or_shutdown(config.poll_interval, &mut shutdown_rx).await {
            return;
        }

        let poll_ctx = read_poll_context(&state);
        if poll_ctx.generation != last_generation {
            last_generation = poll_ctx.generation;
            let head_clone = state
                .snapshots
                .read()
                .expect("snapshot cache lock should not poison")
                .head()
                .clone();
            if let Ok(fp) =
                tokio::task::spawn_blocking(move || build_fingerprint_from_snapshot(&head_clone))
                    .await
            {
                last_fingerprint = fp;
            }
        }

        if let Ok(live_branch) = state.git.current_branch(state.worktree.as_path()).await {
            if live_branch != poll_ctx.active_branch {
                freeze_for_branch_change(&state, poll_ctx.generation, live_branch);
                continue;
            }
        }

        if poll_ctx.branch_frozen {
            continue;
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
            continue;
        };

        if ws.branch != poll_ctx.active_branch {
            freeze_for_branch_change(&state, poll_ctx.generation, ws.branch);
            continue;
        }

        let fp = compute_fingerprint(&ws, poll_ctx.viewed_paths).await;
        if !fp.has_change_from(&last_fingerprint) {
            for (path, meta) in fp.viewed_metadata {
                last_fingerprint.viewed_metadata.entry(path).or_insert(meta);
            }
            continue;
        }

        let first_change_at = Instant::now();
        let mut last_change_at = first_change_at;
        let mut pending_ws = ws;
        let mut pending_fp = fp;
        let mut aborted_for_branch = false;

        loop {
            let since_first = first_change_at.elapsed();
            let since_last = last_change_at.elapsed();
            if since_first >= config.max_coalesce_delay || since_last >= config.coalesce_window {
                break;
            }
            let remaining_quiet = config.coalesce_window.saturating_sub(since_last);
            let remaining_max = config.max_coalesce_delay.saturating_sub(since_first);
            let wait = remaining_quiet.min(remaining_max).min(config.poll_interval);
            if sleep_or_shutdown(wait, &mut shutdown_rx).await {
                return;
            }

            let recheck = read_poll_context(&state);
            if recheck.generation != poll_ctx.generation || recheck.branch_frozen {
                aborted_for_branch = true;
                break;
            }
            if let Ok(live_branch) = state.git.current_branch(state.worktree.as_path()).await {
                if live_branch != poll_ctx.active_branch {
                    freeze_for_branch_change(&state, poll_ctx.generation, live_branch);
                    aborted_for_branch = true;
                    break;
                }
            }
            if let Ok(next_ws) = state
                .git
                .inspect_worktree(
                    state.worktree.as_path(),
                    None,
                    state.explicit_base.as_deref(),
                )
                .await
            {
                if next_ws.branch != poll_ctx.active_branch {
                    freeze_for_branch_change(&state, poll_ctx.generation, next_ws.branch);
                    aborted_for_branch = true;
                    break;
                }
                let next_fp = compute_fingerprint(&next_ws, recheck.viewed_paths).await;
                if next_fp.has_change_from(&pending_fp) {
                    pending_fp = next_fp;
                    pending_ws = next_ws;
                    last_change_at = Instant::now();
                } else {
                    for (path, meta) in next_fp.viewed_metadata {
                        pending_fp.viewed_metadata.entry(path).or_insert(meta);
                    }
                }
            }
        }

        if aborted_for_branch {
            continue;
        }

        if let Some(committed_fp) =
            commit_coalesced_snapshot(&state, poll_ctx.generation, pending_ws).await
        {
            last_fingerprint = committed_fp;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{sync::Arc, time::Duration};

    use axum::http::StatusCode;
    use tokio::sync::Notify;

    use super::run_watcher;
    use crate::review::{
        state::ReviewEvent,
        test_support::{ConfigurableGit, ReviewTestHarness, SnapshotBuilder, TempWorktree},
        types::BranchKey,
        WatchConfig,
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
        let mut rx = harness.state().events_tx.subscribe();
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

        for _ in 0..6 {
            poll_notify.notified().await;
            assert!(rx.try_recv().is_err());
        }

        tokio::time::advance(Duration::from_millis(20)).await;
        let event = tokio::time::timeout(Duration::from_secs(1), rx.recv())
            .await
            .expect("coalesced event should arrive")
            .expect("broadcast channel should stay open");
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
        let mut rx = harness.state().events_tx.subscribe();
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
        let event = tokio::time::timeout(Duration::from_secs(1), rx.recv())
            .await
            .expect("branch_changed event should arrive")
            .expect("channel should stay open");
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
            harness
                .state()
                .snapshots
                .read()
                .unwrap()
                .head()
                .branch
                .as_str(),
            "refs/heads/feat-a"
        );
        assert!(harness.state().context.read().unwrap().branch_frozen);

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
}
