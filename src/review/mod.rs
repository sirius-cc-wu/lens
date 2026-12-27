use std::{
    collections::HashSet,
    future::Future,
    path::{Path, PathBuf},
    pin::Pin,
};

use thiserror::Error;

pub(crate) mod anchors;
pub(crate) mod comments;
pub(crate) mod containment;
pub(crate) mod diff;
pub(crate) mod export;
pub(crate) mod git;
mod page;
pub(crate) mod routes;
pub(crate) mod sections;
pub(crate) mod session;
pub(crate) mod snapshot;
mod state;
pub(crate) mod store;
#[cfg(test)]
pub(crate) mod test_support;
pub(crate) mod types;
mod views;
pub(crate) mod watch;

pub use export::ReviewExportFormat;
pub(crate) use session::{
    export_review, start_review_session, ReviewLaunchRequest, ReviewSession, SHUTDOWN_DRAIN_TIMEOUT,
};
use types::{BranchKey, ChangedFile, CommitSha, ReviewRecord, WorktreeRoot};

#[derive(Debug, Error)]
pub(crate) enum GitError {
    #[error("Path '{path}' does not exist or is unreadable: {reason}")]
    InvalidPath { path: String, reason: String },
    #[error("Path '{0}' is not inside a Git worktree")]
    NotAWorktree(String),
    #[error("Repository at '{0}' is a bare repository; a Git worktree is required")]
    BareRepository(String),
    #[error("Repository at '{0}' has an unborn HEAD; at least one commit is required")]
    UnbornHead(String),
    #[error("Base ref '{0}' could not be resolved to a commit")]
    UnresolvableBase(String),
    #[error("No default base ref found (checked origin/HEAD, origin/main, main, origin/master, master); pass --base <REF>")]
    NoDefaultBase,
    #[error("Base '{base}' shares no common ancestor with HEAD '{head}'")]
    NoMergeBase { base: String, head: String },
    #[error("Git command failed: {0}")]
    CommandFailed(String),
    #[error("Git produced invalid metadata: {0}")]
    InvalidOutput(String),
}

#[derive(Debug, Error)]
pub(crate) enum StoreError {
    #[error("Could not determine a user-local state directory; set LENS_STATE_DIR, XDG_STATE_HOME, or HOME")]
    MissingStateDirectory,
    #[error("Review state directory '{0}' must be an absolute path")]
    RelativeStateDirectory(String),
    #[error("Review state directory '{0}' must be outside the repository worktree and git common directory")]
    StateDirInsideRepository(String),
    #[error("Review state path '{0}' must not be a symlink or non-directory")]
    UnsafeStatePath(String),
    #[error("Could not enforce owner-only permissions on '{path}': {reason}")]
    PermissionError { path: String, reason: String },
    #[error("Review state file '{path}' contains invalid JSON: {reason}")]
    Corrupt { path: String, reason: String },
    #[error(
        "Review state file '{path}' uses unsupported schema_version {found}; expected {expected}"
    )]
    UnsupportedSchemaVersion {
        path: String,
        found: u32,
        expected: u32,
    },
    #[error("Review state I/O failed for '{path}': {reason}")]
    Io { path: String, reason: String },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum BaseUnavailableReason {
    NonRegular,
    Oversized,
    Binary,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum BaseObject {
    Absent,
    Utf8Text(String),
    Unavailable(BaseUnavailableReason),
}

#[derive(Clone, Debug)]
pub(crate) struct WorktreeSnapshot {
    pub(crate) worktree: WorktreeRoot,
    pub(crate) git_common_dir: PathBuf,
    pub(crate) branch: BranchKey,
    pub(crate) base: String,
    pub(crate) merge_base: CommitSha,
    pub(crate) head_sha: CommitSha,
    pub(crate) tracked_paths: HashSet<String>,
    pub(crate) visible_untracked_paths: HashSet<String>,
    pub(crate) changed_files: Vec<ChangedFile>,
}

#[derive(Clone, Debug)]
pub(crate) struct WorktreeIdentity {
    pub(crate) worktree: WorktreeRoot,
    pub(crate) git_common_dir: PathBuf,
    pub(crate) branch: BranchKey,
    pub(crate) tracked_paths: HashSet<String>,
    pub(crate) visible_untracked_paths: HashSet<String>,
}

pub(crate) trait GitPort: Send + Sync {
    fn inspect_worktree<'a>(
        &'a self,
        invocation_directory: &'a Path,
        target: Option<&'a Path>,
        explicit_base: Option<&'a str>,
    ) -> Pin<Box<dyn Future<Output = Result<WorktreeSnapshot, GitError>> + Send + 'a>>;

    fn inspect_worktree_identity<'a>(
        &'a self,
        invocation_directory: &'a Path,
        target: Option<&'a Path>,
    ) -> Pin<Box<dyn Future<Output = Result<WorktreeIdentity, GitError>> + Send + 'a>>;

    fn current_branch<'a>(
        &'a self,
        worktree: &'a Path,
    ) -> Pin<Box<dyn Future<Output = Result<BranchKey, GitError>> + Send + 'a>>;

    fn read_base_text<'a>(
        &'a self,
        root: &'a WorktreeRoot,
        merge_base: &'a CommitSha,
        path: &'a str,
        max_bytes: usize,
    ) -> Pin<Box<dyn Future<Output = Result<BaseObject, GitError>> + Send + 'a>>;
}

pub(crate) trait ReviewStorePort: Send + Sync {
    fn load<'a>(
        &'a self,
        worktree: &'a WorktreeRoot,
        branch: &'a BranchKey,
    ) -> Pin<Box<dyn Future<Output = Result<ReviewRecord, StoreError>> + Send + 'a>>;

    fn save<'a>(
        &'a self,
        worktree: &'a WorktreeRoot,
        record: &'a ReviewRecord,
    ) -> Pin<Box<dyn Future<Output = Result<(), StoreError>> + Send + 'a>>;
}

pub(crate) trait ClockPort: Send + Sync {
    fn now_rfc3339(&self) -> String;
}
