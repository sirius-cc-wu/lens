use std::{
    collections::{BTreeMap, HashMap},
    sync::{Arc, RwLock},
};

use axum::response::sse::Event;
use reqwest::Client;
use serde::Serialize;
use tokio::sync::{broadcast, watch as tokio_watch, Mutex as AsyncMutex};

use super::{
    anchors::{
        build_synced_snapshot, collect_uncached_comment_paths, load_uncached_comment_entries,
        recompute_orphaned_comments_with_extra, sync_section_orders,
    },
    diff::BaseComparison,
    page::ShellContext,
    snapshot::{CachedFileEntry, ReviewSnapshot, SnapshotCache},
    types::{BranchKey, ReviewRecord, SectionKey, SnapshotId, WorktreeRoot},
    ClockPort, GitPort, ReviewStorePort,
};
use crate::markdown::Diagram;

pub(crate) const BROADCAST_CAPACITY: usize = 64;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum ReviewEvent {
    WorktreeUpdated {
        snapshot_id: u64,
        head_sha: String,
        short_head: String,
        head_changed: bool,
        changed_file_count: usize,
        updated_section_count: usize,
    },
    BranchChanged {
        old_branch: String,
        new_branch: String,
    },
    StateSynced,
}

#[derive(Serialize)]
struct WorktreeUpdatedWire<'a> {
    snapshot_id: u64,
    head_sha: &'a str,
    short_head: &'a str,
    head_changed: bool,
    changed_file_count: usize,
    updated_section_count: usize,
}

#[derive(Serialize)]
struct BranchChangedWire<'a> {
    old_branch: &'a str,
    new_branch: &'a str,
}

impl ReviewEvent {
    pub(crate) fn to_sse_event(&self) -> Event {
        match self {
            Self::WorktreeUpdated {
                snapshot_id,
                head_sha,
                short_head,
                head_changed,
                changed_file_count,
                updated_section_count,
            } => {
                let data = serde_json::to_string(&WorktreeUpdatedWire {
                    snapshot_id: *snapshot_id,
                    head_sha,
                    short_head,
                    head_changed: *head_changed,
                    changed_file_count: *changed_file_count,
                    updated_section_count: *updated_section_count,
                })
                .expect("worktree_updated payload serialization cannot fail");
                Event::default().event("worktree_updated").data(data)
            }
            Self::BranchChanged {
                old_branch,
                new_branch,
            } => {
                let data = serde_json::to_string(&BranchChangedWire {
                    old_branch,
                    new_branch,
                })
                .expect("branch_changed payload serialization cannot fail");
                Event::default().event("branch_changed").data(data)
            }
            Self::StateSynced => Event::default().event("state_synced").data("{}"),
        }
    }
}

pub(crate) fn resync_sse_event() -> Event {
    Event::default().event("resync").data("{}")
}

struct SessionContextState {
    generation: u64,
    branch_frozen: bool,
    pending_branch: Option<BranchKey>,
}

pub(crate) struct SnapshotMismatch {
    pub(crate) message: String,
}

pub(crate) enum DiagramLookup {
    Found(Diagram),
    SnapshotUnavailable(BranchKey),
    MissingDiagram,
}

pub(crate) enum RecordUpdateError<E> {
    BranchFrozen,
    Mutation(E),
    Store(String),
}

pub(crate) enum ReloadContextError {
    BaseIncompatible(String),
    Store(String),
    Snapshot(String),
}

pub(crate) struct PollContext {
    pub(crate) generation: u64,
    pub(crate) active_branch: BranchKey,
    pub(crate) viewed_paths: Vec<String>,
    pub(crate) branch_frozen: bool,
}

pub(crate) struct RecordGuard<'a> {
    state: &'a ReviewAppState,
    _guard: tokio::sync::MutexGuard<'a, ()>,
}

impl<'a> RecordGuard<'a> {
    pub(crate) async fn update_record_locked<T, E, F>(
        &self,
        mutate: F,
    ) -> Result<T, RecordUpdateError<E>>
    where
        F: FnOnce(&mut ReviewRecord) -> Result<(T, bool), E>,
    {
        if self.state.is_branch_frozen() {
            return Err(RecordUpdateError::BranchFrozen);
        }
        let mut next_record = self.state.record_snapshot();
        let (output, should_persist) =
            mutate(&mut next_record).map_err(RecordUpdateError::Mutation)?;
        if should_persist {
            self.state
                .store
                .save(&self.state.worktree, &next_record)
                .await
                .map_err(|err| RecordUpdateError::Store(err.to_string()))?;
            *self
                .state
                .record
                .write()
                .expect("record lock should not poison") = next_record;
            self.state.publish_event(ReviewEvent::StateSynced);
        }
        Ok(output)
    }
}

fn resolve_snapshot_in_cache(
    cache: &SnapshotCache,
    requested: Option<SnapshotId>,
) -> Result<(Arc<ReviewSnapshot>, bool), SnapshotMismatch> {
    let head = cache.head();
    let Some(requested_id) = requested else {
        return Ok((head, true));
    };
    let snapshot = cache
        .get_for_branch(requested_id, &head.branch)
        .ok_or_else(|| SnapshotMismatch {
            message: format!(
                "Requested snapshot_id '{}' is unavailable for branch '{}'.",
                requested_id.get(),
                head.branch
            ),
        })?;
    let is_head = requested_id == head.id;
    Ok((snapshot, is_head))
}

pub(crate) struct ReviewAppStateInit {
    pub(crate) git: Arc<dyn GitPort>,
    pub(crate) store: Arc<dyn ReviewStorePort>,
    pub(crate) clock: Arc<dyn ClockPort>,
    pub(crate) explicit_base: Option<String>,
    pub(crate) initial_snapshot: ReviewSnapshot,
    pub(crate) record: ReviewRecord,
    pub(crate) session_token: String,
    pub(crate) client: Client,
    pub(crate) plantuml_server: String,
    pub(crate) shutdown_rx: tokio_watch::Receiver<bool>,
}

pub(crate) struct ReviewAppState {
    pub(super) session_token: String,
    pub(crate) git: Arc<dyn GitPort>,
    pub(crate) store: Arc<dyn ReviewStorePort>,
    pub(crate) clock: Arc<dyn ClockPort>,
    pub(crate) worktree: WorktreeRoot,
    pub(crate) explicit_base: Option<String>,
    snapshots: RwLock<SnapshotCache>,
    record: RwLock<ReviewRecord>,
    context: RwLock<SessionContextState>,
    events_tx: broadcast::Sender<ReviewEvent>,
    shutdown_rx: tokio_watch::Receiver<bool>,
    record_lock: AsyncMutex<()>,
    pub(super) client: Client,
    pub(super) plantuml_server: String,
}

impl ReviewAppState {
    pub(crate) fn new(init: ReviewAppStateInit) -> Self {
        let worktree = init.initial_snapshot.worktree.clone();
        let (events_tx, _) = broadcast::channel(BROADCAST_CAPACITY);
        Self {
            session_token: init.session_token,
            git: init.git,
            store: init.store,
            clock: init.clock,
            worktree,
            explicit_base: init.explicit_base,
            snapshots: RwLock::new(SnapshotCache::new(init.initial_snapshot)),
            record: RwLock::new(init.record),
            context: RwLock::new(SessionContextState {
                generation: 0,
                branch_frozen: false,
                pending_branch: None,
            }),
            events_tx,
            shutdown_rx: init.shutdown_rx,
            record_lock: AsyncMutex::new(()),
            client: init.client,
            plantuml_server: crate::plantuml::server_from_value(Some(&init.plantuml_server)),
        }
    }

    pub(crate) fn branch_context(&self) -> (bool, Option<String>) {
        let ctx = self
            .context
            .read()
            .expect("context state lock should not poison");
        (
            ctx.branch_frozen,
            ctx.pending_branch.as_ref().map(BranchKey::to_string),
        )
    }

    pub(crate) fn head_snapshot(&self) -> Arc<ReviewSnapshot> {
        self.snapshots
            .read()
            .expect("snapshot cache lock should not poison")
            .head()
    }

    pub(crate) fn record_snapshot(&self) -> ReviewRecord {
        self.record
            .read()
            .expect("record lock should not poison")
            .clone()
    }

    pub(crate) fn subscribe_events(&self) -> broadcast::Receiver<ReviewEvent> {
        self.events_tx.subscribe()
    }

    pub(crate) fn publish_event(&self, event: ReviewEvent) {
        let _ = self.events_tx.send(event);
    }

    pub(crate) fn shutdown_receiver(&self) -> tokio_watch::Receiver<bool> {
        self.shutdown_rx.clone()
    }

    pub(crate) fn resolve_snapshot(
        &self,
        requested: Option<SnapshotId>,
    ) -> Result<(Arc<ReviewSnapshot>, bool), SnapshotMismatch> {
        let cache = self
            .snapshots
            .read()
            .expect("snapshot cache lock should not poison");
        resolve_snapshot_in_cache(&cache, requested)
    }

    pub(crate) fn resolve_snapshot_with_entry(
        &self,
        requested: Option<SnapshotId>,
        path: &str,
    ) -> Result<(Arc<ReviewSnapshot>, bool, Option<CachedFileEntry>), SnapshotMismatch> {
        let cache = self
            .snapshots
            .read()
            .expect("snapshot cache lock should not poison");
        let (snapshot, is_head) = resolve_snapshot_in_cache(&cache, requested)?;
        let cached_entry = cache.file_entry(snapshot.id, path);
        Ok((snapshot, is_head, cached_entry))
    }

    pub(crate) fn cached_file_entry(
        &self,
        snapshot_id: SnapshotId,
        path: &str,
    ) -> Option<CachedFileEntry> {
        self.snapshots
            .read()
            .expect("snapshot cache lock should not poison")
            .file_entry(snapshot_id, path)
    }

    pub(crate) fn base_comparison(
        &self,
        id: SnapshotId,
        branch: &BranchKey,
        path: &str,
    ) -> Option<BaseComparison> {
        self.snapshots
            .read()
            .expect("snapshot cache lock should not poison")
            .base_comparison(id, branch, path)
    }

    pub(crate) fn store_base_comparison(
        &self,
        id: SnapshotId,
        branch: &BranchKey,
        path: String,
        comparison: BaseComparison,
    ) -> bool {
        self.snapshots
            .write()
            .expect("snapshot cache lock should not poison")
            .store_base_comparison(id, branch, path, comparison)
    }

    pub(crate) fn cache_viewed_file_if_current(
        &self,
        snapshot_id: SnapshotId,
        branch: &BranchKey,
        path: String,
        entry: CachedFileEntry,
    ) {
        let mut cache = self
            .snapshots
            .write()
            .expect("snapshot cache lock should not poison");
        if cache.head_id() == snapshot_id && &cache.head().branch == branch {
            cache.cache_viewed_file_on_head(path, entry);
        }
    }

    pub(crate) fn store_diagrams(
        &self,
        snapshot_id: SnapshotId,
        branch: &BranchKey,
        diagrams: Vec<(String, Diagram)>,
    ) {
        if diagrams.is_empty() {
            return;
        }
        let mut cache = self
            .snapshots
            .write()
            .expect("snapshot cache lock should not poison");
        for (key, diagram) in diagrams {
            cache.store_diagram_for_branch(snapshot_id, branch, key, diagram);
        }
    }

    pub(crate) fn lookup_diagram(&self, id: SnapshotId, key: &str) -> DiagramLookup {
        let cache = self
            .snapshots
            .read()
            .expect("snapshot cache lock should not poison");
        let active_branch = cache.head().branch.clone();
        if cache.get_for_branch(id, &active_branch).is_none() {
            return DiagramLookup::SnapshotUnavailable(active_branch);
        }
        match cache.diagram(id, key) {
            Some(diagram) => DiagramLookup::Found(diagram),
            None => DiagramLookup::MissingDiagram,
        }
    }

    pub(crate) fn live_section_orders(
        &self,
        record: &ReviewRecord,
    ) -> BTreeMap<String, Vec<SectionKey>> {
        let mut section_orders = record.section_orders.clone();
        let cache = self
            .snapshots
            .read()
            .expect("snapshot cache lock should not poison");
        let head_id = cache.head_id();
        section_orders.extend(cache.section_orders_for(head_id));
        section_orders
    }

    pub(crate) fn read_poll_context(&self) -> PollContext {
        let ctx = self
            .context
            .read()
            .expect("context state lock should not poison");
        let cache = self
            .snapshots
            .read()
            .expect("snapshot cache lock should not poison");
        let head = cache.head();
        PollContext {
            generation: ctx.generation,
            active_branch: head.branch.clone(),
            viewed_paths: cache.viewed_paths(head.id),
            branch_frozen: ctx.branch_frozen,
        }
    }

    pub(crate) fn freeze_branch(&self, expected_gen: u64, live_branch: BranchKey) {
        let event = {
            let active_branch = self
                .snapshots
                .read()
                .expect("snapshot cache lock should not poison")
                .head()
                .branch
                .clone();
            let mut ctx = self
                .context
                .write()
                .expect("context state lock should not poison");
            if ctx.generation != expected_gen || live_branch == active_branch {
                return;
            }
            let should_emit =
                !ctx.branch_frozen || ctx.pending_branch.as_ref() != Some(&live_branch);
            ctx.branch_frozen = true;
            ctx.pending_branch = Some(live_branch.clone());
            should_emit.then(|| ReviewEvent::BranchChanged {
                old_branch: active_branch.to_string(),
                new_branch: live_branch.to_string(),
            })
        };
        if let Some(event) = event {
            self.publish_event(event);
        }
    }

    pub(crate) fn allocate_snapshot_id(&self) -> SnapshotId {
        self.snapshots
            .write()
            .expect("snapshot cache lock should not poison")
            .allocate_id()
    }

    pub(crate) fn insert_snapshot(
        &self,
        snapshot: ReviewSnapshot,
    ) -> Option<(Arc<ReviewSnapshot>, Arc<ReviewSnapshot>)> {
        let mut cache = self
            .snapshots
            .write()
            .expect("snapshot cache lock should not poison");
        let prev = cache.head();
        if prev.branch != snapshot.branch {
            return None;
        }
        cache.insert(snapshot);
        Some((prev, cache.head()))
    }

    pub(crate) async fn lock_record(&self) -> RecordGuard<'_> {
        let _guard = self.record_lock.lock().await;
        RecordGuard {
            state: self,
            _guard,
        }
    }

    pub(crate) fn is_branch_frozen(&self) -> bool {
        self.context
            .read()
            .expect("context state lock should not poison")
            .branch_frozen
    }

    pub(crate) async fn update_record_if_unfrozen<T, E, F>(
        &self,
        mutate: F,
    ) -> Result<T, RecordUpdateError<E>>
    where
        F: FnOnce(&mut ReviewRecord) -> Result<(T, bool), E>,
    {
        let guard = self.lock_record().await;
        guard.update_record_locked(mutate).await
    }

    pub(crate) async fn commit_coalesced_snapshot<F>(
        &self,
        expected_gen: u64,
        new_snapshot: ReviewSnapshot,
        build_event: F,
    ) -> bool
    where
        F: FnOnce(&ReviewSnapshot, &ReviewSnapshot) -> ReviewEvent,
    {
        let event = {
            let _guard = self.record_lock.lock().await;
            let ctx_ok = {
                let ctx = self
                    .context
                    .read()
                    .expect("context state lock should not poison");
                ctx.generation == expected_gen && !ctx.branch_frozen
            };
            if !ctx_ok {
                return false;
            }
            let Some((prev, committed)) = self.insert_snapshot(new_snapshot) else {
                return false;
            };
            let ev = build_event(&prev, &committed);

            let mut next_record = self.record_snapshot();
            let uncached_paths = collect_uncached_comment_paths(&next_record, &committed);
            let extra_entries = if uncached_paths.is_empty() {
                HashMap::new()
            } else {
                let snap_for_load = committed.clone();
                tokio::task::spawn_blocking(move || {
                    load_uncached_comment_entries(&snap_for_load, &uncached_paths)
                })
                .await
                .unwrap_or_default()
            };
            let orders_changed = sync_section_orders(&mut next_record, &committed);
            let orphans_changed = recompute_orphaned_comments_with_extra(
                &mut next_record,
                &committed,
                &extra_entries,
            );
            if (orders_changed || orphans_changed)
                && self.store.save(&self.worktree, &next_record).await.is_ok()
            {
                *self.record.write().expect("record lock should not poison") = next_record;
            }
            ev
        };
        self.publish_event(event);
        true
    }

    pub(crate) async fn reload_context(&self) -> Result<(), ReloadContextError> {
        let _guard = self.record_lock.lock().await;
        let worktree_snapshot = self
            .git
            .inspect_worktree(self.worktree.as_path(), None, self.explicit_base.as_deref())
            .await
            .map_err(|err| ReloadContextError::BaseIncompatible(err.to_string()))?;
        let new_record = self
            .store
            .load(&worktree_snapshot.worktree, &worktree_snapshot.branch)
            .await
            .map_err(|err| ReloadContextError::Store(err.to_string()))?;
        let new_id = self.allocate_snapshot_id();
        let (new_snapshot, new_record, record_changed) = tokio::task::spawn_blocking(move || {
            build_synced_snapshot(new_id, worktree_snapshot, new_record)
        })
        .await
        .map_err(|err| ReloadContextError::Snapshot(err.to_string()))?;
        let mut final_record = new_record;
        if record_changed
            && self
                .store
                .save(&self.worktree, &final_record)
                .await
                .is_err()
        {
            final_record = self
                .store
                .load(&self.worktree, &new_snapshot.branch)
                .await
                .unwrap_or(final_record);
        }
        self.snapshots
            .write()
            .expect("snapshot cache lock should not poison")
            .clear_and_reset(new_snapshot);
        *self.record.write().expect("record lock should not poison") = final_record;
        {
            let mut ctx = self
                .context
                .write()
                .expect("context state lock should not poison");
            ctx.generation = ctx.generation.saturating_add(1);
            ctx.branch_frozen = false;
            ctx.pending_branch = None;
        }
        self.publish_event(ReviewEvent::StateSynced);
        Ok(())
    }

    pub(super) fn owned_shell_context(&self) -> OwnedShellContext {
        let head = self.head_snapshot();
        self.owned_shell_context_for(&head)
    }

    pub(super) fn owned_shell_context_for(&self, snapshot: &ReviewSnapshot) -> OwnedShellContext {
        let (branch_frozen, pending_branch) = self.branch_context();
        OwnedShellContext {
            base: snapshot.base.clone(),
            branch: snapshot.branch.to_string(),
            head_sha: snapshot.head_sha.as_str().to_owned(),
            short_head: snapshot.head_sha.short().to_owned(),
            snapshot_id: snapshot.id.get(),
            branch_frozen,
            pending_branch,
        }
    }
}

pub(super) struct OwnedShellContext {
    pub(super) base: String,
    pub(super) branch: String,
    pub(super) head_sha: String,
    pub(super) short_head: String,
    pub(super) snapshot_id: u64,
    pub(super) branch_frozen: bool,
    pub(super) pending_branch: Option<String>,
}

impl OwnedShellContext {
    pub(super) fn as_ref<'a>(&'a self, session_token: &'a str) -> ShellContext<'a> {
        ShellContext {
            session_token,
            base: &self.base,
            branch: &self.branch,
            head_sha: &self.head_sha,
            short_head: &self.short_head,
            snapshot_id: self.snapshot_id,
            branch_frozen: self.branch_frozen,
            pending_branch: self.pending_branch.as_deref(),
        }
    }
}
