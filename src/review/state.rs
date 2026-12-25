use std::sync::{Arc, RwLock};

use axum::response::sse::Event;
use reqwest::Client;
use serde::Serialize;
use tokio::sync::{broadcast, watch as tokio_watch, Mutex as AsyncMutex};

use super::{
    page::ShellContext,
    snapshot::{ReviewSnapshot, SnapshotCache},
    types::{BranchKey, ReviewRecord, SnapshotId, WorktreeRoot},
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

pub(crate) struct SessionContextState {
    pub(crate) generation: u64,
    pub(crate) branch_frozen: bool,
    pub(crate) pending_branch: Option<BranchKey>,
}

pub(crate) struct ReviewAppState {
    pub(super) session_token: String,
    pub(crate) git: Arc<dyn GitPort>,
    pub(crate) store: Arc<dyn ReviewStorePort>,
    pub(crate) clock: Arc<dyn ClockPort>,
    pub(crate) worktree: WorktreeRoot,
    pub(crate) explicit_base: Option<String>,
    pub(crate) snapshots: RwLock<SnapshotCache>,
    pub(crate) record: RwLock<ReviewRecord>,
    pub(crate) context: RwLock<SessionContextState>,
    pub(crate) events_tx: broadcast::Sender<ReviewEvent>,
    pub(crate) shutdown_rx: tokio_watch::Receiver<bool>,
    pub(crate) record_lock: AsyncMutex<()>,
    pub(super) client: Client,
    pub(super) plantuml_server: String,
}

impl ReviewAppState {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        git: Arc<dyn GitPort>,
        store: Arc<dyn ReviewStorePort>,
        clock: Arc<dyn ClockPort>,
        explicit_base: Option<String>,
        initial_snapshot: ReviewSnapshot,
        record: ReviewRecord,
        session_token: String,
        client: Client,
        plantuml_server: String,
        shutdown_rx: tokio_watch::Receiver<bool>,
    ) -> Self {
        let worktree = initial_snapshot.worktree.clone();
        let (events_tx, _) = broadcast::channel(BROADCAST_CAPACITY);
        Self {
            session_token,
            git,
            store,
            clock,
            worktree,
            explicit_base,
            snapshots: RwLock::new(SnapshotCache::new(initial_snapshot)),
            record: RwLock::new(record),
            context: RwLock::new(SessionContextState {
                generation: 0,
                branch_frozen: false,
                pending_branch: None,
            }),
            events_tx,
            shutdown_rx,
            record_lock: AsyncMutex::new(()),
            client,
            plantuml_server: crate::plantuml::server_from_value(Some(&plantuml_server)),
        }
    }

    pub(super) fn branch_context(&self) -> (bool, Option<String>) {
        let ctx = self
            .context
            .read()
            .expect("context state lock should not poison");
        (
            ctx.branch_frozen,
            ctx.pending_branch.as_ref().map(BranchKey::to_string),
        )
    }

    pub(super) fn owned_shell_context(&self) -> OwnedShellContext {
        let (branch_frozen, pending_branch) = self.branch_context();
        let cache = self
            .snapshots
            .read()
            .expect("snapshot cache lock should not poison");
        let head = cache.head();
        OwnedShellContext {
            base: head.base.clone(),
            branch: head.branch.to_string(),
            head_sha: head.head_sha.as_str().to_owned(),
            short_head: head.head_sha.short().to_owned(),
            snapshot_id: head.id.get(),
            branch_frozen,
            pending_branch,
        }
    }

    pub(super) fn owned_shell_context_from_fields(
        &self,
        base: String,
        branch: &BranchKey,
        head_sha: String,
        short_head: String,
        snapshot_id: SnapshotId,
    ) -> OwnedShellContext {
        let (branch_frozen, pending_branch) = self.branch_context();
        OwnedShellContext {
            base,
            branch: branch.to_string(),
            head_sha,
            short_head,
            snapshot_id: snapshot_id.get(),
            branch_frozen,
            pending_branch,
        }
    }

    pub(super) fn active_branch(&self) -> BranchKey {
        self.snapshots
            .read()
            .expect("snapshot cache lock should not poison")
            .head()
            .branch
            .clone()
    }

    pub(super) fn diagram_for_branch(
        &self,
        id: SnapshotId,
        branch: &BranchKey,
        key: &str,
    ) -> Option<Diagram> {
        self.snapshots
            .read()
            .expect("snapshot cache lock should not poison")
            .get_for_branch(id, branch)?
            .diagrams
            .get(key)
            .cloned()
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
