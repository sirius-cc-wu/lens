use std::{
    collections::HashMap,
    fs::{self, DirBuilder, File, OpenOptions, Permissions},
    future::Future,
    io::{ErrorKind, Read, Write},
    os::unix::{
        ffi::OsStrExt,
        fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt},
    },
    path::{Component, Path, PathBuf},
    pin::Pin,
    sync::{Arc, Mutex},
};

use sha2::{Digest, Sha256};
use thiserror::Error;
use tokio::sync::Mutex as AsyncMutex;

use super::{
    containment,
    types::{BranchKey, ReviewRecord, WorktreeRoot, REVIEW_SCHEMA_VERSION},
    ReviewStorePort,
};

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

fn io_err(path: &Path, reason: impl ToString) -> StoreError {
    StoreError::Io {
        path: path.display().to_string(),
        reason: reason.to_string(),
    }
}

pub(crate) struct AtomicJsonReviewStore {
    state_dir: PathBuf,
    locks: Mutex<HashMap<PathBuf, Arc<AsyncMutex<()>>>>,
}

impl AtomicJsonReviewStore {
    pub(crate) async fn new(
        state_dir: PathBuf,
        worktree: &WorktreeRoot,
        git_common_dir: &Path,
    ) -> Result<Self, StoreError> {
        let worktree = worktree.clone();
        let git_common_dir = git_common_dir.to_path_buf();
        let task_state_dir = state_dir.clone();
        let canonical_dir = tokio::task::spawn_blocking(move || {
            let leaf_path = ensure_outside_repository(&task_state_dir, &worktree, &git_common_dir)?;
            ensure_private_directory(&leaf_path)?;
            let canonical_dir = fs::canonicalize(&leaf_path).map_err(|e| io_err(&leaf_path, e))?;
            ensure_outside_repository(&canonical_dir, &worktree, &git_common_dir)?;
            probe_directory_writable(&canonical_dir)?;
            Ok(canonical_dir)
        })
        .await
        .map_err(|e| io_err(&state_dir, e))??;
        Ok(Self {
            state_dir: canonical_dir,
            locks: Mutex::new(HashMap::new()),
        })
    }

    pub(crate) fn record_path(&self, worktree: &WorktreeRoot, branch: &BranchKey) -> PathBuf {
        self.state_dir
            .join(format!("{}.json", record_key_hex(worktree, branch)))
    }

    pub(crate) async fn load_readonly(
        state_dir: PathBuf,
        worktree: &WorktreeRoot,
        git_common_dir: &Path,
        branch: &BranchKey,
    ) -> Result<ReviewRecord, StoreError> {
        let worktree = worktree.clone();
        let git_common_dir = git_common_dir.to_path_buf();
        let branch = branch.clone();
        let task_state_dir = state_dir.clone();
        tokio::task::spawn_blocking(move || {
            let leaf_path = ensure_outside_repository(&task_state_dir, &worktree, &git_common_dir)?;
            let meta = match fs::symlink_metadata(&leaf_path) {
                Ok(meta) => meta,
                Err(e) if e.kind() == ErrorKind::NotFound => {
                    return Ok(ReviewRecord::new(&worktree, branch));
                }
                Err(e) => return Err(io_err(&leaf_path, e)),
            };
            if meta.file_type().is_symlink() || !meta.is_dir() {
                return Err(StoreError::UnsafeStatePath(leaf_path.display().to_string()));
            }
            let canonical_dir = fs::canonicalize(&leaf_path).map_err(|e| io_err(&leaf_path, e))?;
            ensure_outside_repository(&canonical_dir, &worktree, &git_common_dir)?;
            let record_path =
                canonical_dir.join(format!("{}.json", record_key_hex(&worktree, &branch)));
            load_record_file(&record_path, &worktree, &branch)
        })
        .await
        .map_err(|e| io_err(&state_dir, e))?
    }

    fn key_lock(&self, path: &Path) -> Arc<AsyncMutex<()>> {
        self.locks
            .lock()
            .expect("store lock map should not poison")
            .entry(path.to_path_buf())
            .or_insert_with(|| Arc::new(AsyncMutex::new(())))
            .clone()
    }
}

impl ReviewStorePort for AtomicJsonReviewStore {
    fn load<'a>(
        &'a self,
        worktree: &'a WorktreeRoot,
        branch: &'a BranchKey,
    ) -> Pin<Box<dyn Future<Output = Result<ReviewRecord, StoreError>> + Send + 'a>> {
        let path = self.record_path(worktree, branch);
        let lock = self.key_lock(&path);
        let worktree = worktree.clone();
        let branch = branch.clone();
        Box::pin(async move {
            let _guard = lock.lock().await;
            let task_path = path.clone();
            tokio::task::spawn_blocking(move || load_record_file(&task_path, &worktree, &branch))
                .await
                .map_err(|e| io_err(&path, e))?
        })
    }

    fn save<'a>(
        &'a self,
        worktree: &'a WorktreeRoot,
        record: &'a ReviewRecord,
    ) -> Pin<Box<dyn Future<Output = Result<(), StoreError>> + Send + 'a>> {
        let path = self.record_path(worktree, &record.branch);
        let lock = self.key_lock(&path);
        let state_dir = self.state_dir.clone();
        let record = record.clone();
        Box::pin(async move {
            let _guard = lock.lock().await;
            let task_path = path.clone();
            tokio::task::spawn_blocking(move || save_record_file(&state_dir, &task_path, &record))
                .await
                .map_err(|e| io_err(&path, e))?
        })
    }
}

pub(crate) fn resolve_state_dir(
    invocation_directory: &Path,
    state_dir_override: Option<&Path>,
    xdg_state_home: Option<&Path>,
    home: Option<&Path>,
) -> Result<PathBuf, StoreError> {
    if let Some(dir) = non_empty_path(state_dir_override) {
        return Ok(if dir.is_absolute() {
            dir.to_path_buf()
        } else {
            invocation_directory.join(dir)
        });
    }
    if let Some(xdg) = non_empty_path(xdg_state_home).filter(|p| p.is_absolute()) {
        return Ok(xdg.join("lens").join("review"));
    }
    if let Some(home) = non_empty_path(home).filter(|p| p.is_absolute()) {
        return Ok(home
            .join(".local")
            .join("state")
            .join("lens")
            .join("review"));
    }
    Err(StoreError::MissingStateDirectory)
}

fn non_empty_path(path: Option<&Path>) -> Option<&Path> {
    path.filter(|p| !p.as_os_str().is_empty())
}

pub(crate) fn ensure_outside_repository(
    state_dir: &Path,
    worktree: &WorktreeRoot,
    git_common_dir: &Path,
) -> Result<PathBuf, StoreError> {
    if !state_dir.is_absolute() {
        return Err(StoreError::RelativeStateDirectory(
            state_dir.display().to_string(),
        ));
    }
    let leaf_path = resolve_components_left_to_right(state_dir);
    let check_state = fs::canonicalize(&leaf_path).unwrap_or_else(|_| leaf_path.clone());
    let resolved_common = {
        let resolved = resolve_components_left_to_right(git_common_dir);
        fs::canonicalize(&resolved).unwrap_or(resolved)
    };
    if check_state.starts_with(worktree.as_path()) || check_state.starts_with(&resolved_common) {
        return Err(StoreError::StateDirInsideRepository(
            state_dir.display().to_string(),
        ));
    }
    Ok(leaf_path)
}

fn resolve_components_left_to_right(path: &Path) -> PathBuf {
    let components: Vec<Component<'_>> = path
        .components()
        .filter(|component| !matches!(component, Component::CurDir))
        .collect();
    let mut resolved = PathBuf::new();
    for (index, component) in components.iter().enumerate() {
        let has_next = index + 1 < components.len();
        match component {
            Component::Prefix(prefix) => {
                resolved.clear();
                resolved.push(prefix.as_os_str());
            }
            Component::RootDir => {
                resolved.push(component.as_os_str());
            }
            Component::CurDir => {}
            Component::Normal(seg) => {
                resolved.push(seg);
                if has_next {
                    if let Ok(canonical) = fs::canonicalize(&resolved) {
                        resolved = canonical;
                    }
                }
            }
            Component::ParentDir => {
                if let Ok(canonical) = fs::canonicalize(&resolved) {
                    resolved = canonical;
                }
                resolved.pop();
            }
        }
    }
    resolved
}

pub(crate) fn ensure_private_directory(dir: &Path) -> Result<(), StoreError> {
    let existed = match fs::symlink_metadata(dir) {
        Ok(m) if m.file_type().is_symlink() || !m.is_dir() => {
            return Err(StoreError::UnsafeStatePath(dir.display().to_string()));
        }
        Ok(m) => {
            let mode = m.permissions().mode();
            if (mode & 0o700) != 0o700 {
                return Err(StoreError::PermissionError {
                    path: dir.display().to_string(),
                    reason: format!(
                        "existing directory lacks owner rwx permissions (mode {:04o})",
                        mode & 0o777
                    ),
                });
            }
            true
        }
        Err(e) if e.kind() == ErrorKind::NotFound => {
            DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(dir)
                .map_err(|err| io_err(dir, err))?;
            false
        }
        Err(e) => return Err(io_err(dir, e)),
    };
    let meta = fs::symlink_metadata(dir).map_err(|e| io_err(dir, e))?;
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return Err(StoreError::UnsafeStatePath(dir.display().to_string()));
    }
    let current_mode = meta.permissions().mode();
    if !existed || (current_mode & 0o077) != 0 {
        fs::set_permissions(dir, Permissions::from_mode(0o700)).map_err(|e| {
            StoreError::PermissionError {
                path: dir.display().to_string(),
                reason: e.to_string(),
            }
        })?;
    }
    let verified = fs::symlink_metadata(dir).map_err(|e| io_err(dir, e))?;
    if (verified.permissions().mode() & 0o777) != 0o700 {
        return Err(StoreError::PermissionError {
            path: dir.display().to_string(),
            reason: "directory permissions are not 0700".to_owned(),
        });
    }
    Ok(())
}

fn probe_directory_writable(dir: &Path) -> Result<(), StoreError> {
    let mut suffix = [0u8; 8];
    getrandom::getrandom(&mut suffix).map_err(|e| io_err(dir, e))?;
    let probe_path = dir.join(format!(".review-probe-{:016x}", u64::from_ne_bytes(suffix)));
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&probe_path)
        .map_err(|e| io_err(dir, e))?;
    drop(file);
    fs::remove_file(&probe_path).map_err(|e| io_err(&probe_path, e))
}

pub(crate) fn record_key_hex(worktree: &WorktreeRoot, branch: &BranchKey) -> String {
    let mut hasher = Sha256::new();
    hasher.update(worktree.as_path().as_os_str().as_bytes());
    hasher.update([0u8]);
    hasher.update(branch.as_str().as_bytes());
    format!("{:x}", hasher.finalize())
}

fn load_record_file(
    path: &Path,
    worktree: &WorktreeRoot,
    branch: &BranchKey,
) -> Result<ReviewRecord, StoreError> {
    let mut file = match containment::open_regular_file_nofollow(path) {
        Some(file) => file,
        None => match fs::symlink_metadata(path) {
            Err(e) if e.kind() == ErrorKind::NotFound => {
                return Ok(ReviewRecord::new(worktree, branch.clone()));
            }
            Ok(m) if !m.file_type().is_symlink() && m.file_type().is_file() => {
                return Err(StoreError::PermissionError {
                    path: path.display().to_string(),
                    reason: "file is unreadable".to_owned(),
                });
            }
            Ok(_) => {
                return Err(StoreError::UnsafeStatePath(path.display().to_string()));
            }
            Err(e) => return Err(io_err(path, e)),
        },
    };
    let path_str = path.display().to_string();
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).map_err(|e| io_err(path, e))?;
    let probe: serde_json::Value =
        serde_json::from_slice(&bytes).map_err(|e| StoreError::Corrupt {
            path: path_str.clone(),
            reason: e.to_string(),
        })?;
    let found = probe
        .get("schema_version")
        .and_then(serde_json::Value::as_u64)
        .and_then(|v| u32::try_from(v).ok())
        .ok_or_else(|| StoreError::Corrupt {
            path: path_str.clone(),
            reason: "missing or invalid schema_version".to_owned(),
        })?;
    if found != REVIEW_SCHEMA_VERSION {
        return Err(StoreError::UnsupportedSchemaVersion {
            path: path_str,
            found,
            expected: REVIEW_SCHEMA_VERSION,
        });
    }
    serde_json::from_value(probe).map_err(|e| StoreError::Corrupt {
        path: path_str,
        reason: e.to_string(),
    })
}

fn save_record_file(
    state_dir: &Path,
    target_path: &Path,
    record: &ReviewRecord,
) -> Result<(), StoreError> {
    if record.schema_version != REVIEW_SCHEMA_VERSION {
        return Err(StoreError::UnsupportedSchemaVersion {
            path: target_path.display().to_string(),
            found: record.schema_version,
            expected: REVIEW_SCHEMA_VERSION,
        });
    }
    ensure_private_directory(state_dir)?;
    let bytes = serde_json::to_vec(record).map_err(|e| StoreError::Corrupt {
        path: target_path.display().to_string(),
        reason: e.to_string(),
    })?;
    let mut suffix = [0u8; 8];
    getrandom::getrandom(&mut suffix).map_err(|e| io_err(state_dir, e))?;
    let temp_path = state_dir.join(format!(
        ".review-tmp-{:016x}.json",
        u64::from_ne_bytes(suffix)
    ));

    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&temp_path)
        .map_err(|e| io_err(&temp_path, e))?;
    let write_res = file
        .set_permissions(Permissions::from_mode(0o600))
        .map_err(|e| StoreError::PermissionError {
            path: temp_path.display().to_string(),
            reason: e.to_string(),
        })
        .and_then(|()| file.write_all(&bytes).map_err(|e| io_err(&temp_path, e)))
        .and_then(|()| file.sync_all().map_err(|e| io_err(&temp_path, e)));
    drop(file);
    if let Err(err) = write_res {
        let _ = fs::remove_file(&temp_path);
        return Err(err);
    }
    fs::rename(&temp_path, target_path).map_err(|e| {
        let _ = fs::remove_file(&temp_path);
        io_err(target_path, e)
    })?;
    File::open(state_dir)
        .and_then(|dir| dir.sync_all())
        .map_err(|e| io_err(state_dir, e))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::review::types::SectionKey;

    struct StoreFixture {
        base: PathBuf,
        worktree: WorktreeRoot,
        common_dir: PathBuf,
        state_dir: PathBuf,
    }

    impl StoreFixture {
        fn new(name: &str) -> Self {
            let base = std::env::temp_dir()
                .join(format!("lens-review-store-{}-{name}", std::process::id()));
            let _ = fs::remove_dir_all(&base);
            let (wt, common, state_dir) =
                (base.join("wt"), base.join("common"), base.join("state"));
            fs::create_dir_all(&wt).unwrap();
            fs::create_dir_all(&common).unwrap();
            Self {
                base,
                worktree: WorktreeRoot::new(wt).unwrap(),
                common_dir: fs::canonicalize(common).unwrap(),
                state_dir,
            }
        }
    }

    impl Drop for StoreFixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.base);
        }
    }

    #[test]
    fn resolve_state_dir_then_follows_override_xdg_home_precedence() {
        let inv = Path::new("/work/repo");
        assert_eq!(
            resolve_state_dir(
                inv,
                Some(Path::new("/o")),
                Some(Path::new("/x")),
                Some(Path::new("/h"))
            )
            .unwrap(),
            PathBuf::from("/o")
        );
        assert_eq!(
            resolve_state_dir(
                inv,
                Some(Path::new("../state")),
                Some(Path::new("/x")),
                Some(Path::new("/h"))
            )
            .unwrap(),
            PathBuf::from("/work/repo/../state")
        );
        assert_eq!(
            resolve_state_dir(inv, None, Some(Path::new("/x")), Some(Path::new("/h"))).unwrap(),
            PathBuf::from("/x/lens/review")
        );
        assert_eq!(
            resolve_state_dir(
                inv,
                None,
                Some(Path::new("relative/xdg")),
                Some(Path::new("/h"))
            )
            .unwrap(),
            PathBuf::from("/h/.local/state/lens/review")
        );
        assert!(matches!(
            resolve_state_dir(inv, None, Some(Path::new("relative/xdg")), None),
            Err(StoreError::MissingStateDirectory)
        ));
        assert_eq!(
            resolve_state_dir(inv, None, None, Some(Path::new("/h"))).unwrap(),
            PathBuf::from("/h/.local/state/lens/review")
        );
        assert!(matches!(
            resolve_state_dir(inv, None, None, None),
            Err(StoreError::MissingStateDirectory)
        ));
    }

    #[tokio::test]
    async fn state_dir_inside_worktree_or_git_common_dir_then_rejected() {
        let f = StoreFixture::new("inside-repo");
        assert!(matches!(
            AtomicJsonReviewStore::new(
                f.worktree.as_path().join("new/nested"),
                &f.worktree,
                &f.common_dir
            )
            .await,
            Err(StoreError::StateDirInsideRepository(_))
        ));
        assert!(matches!(
            AtomicJsonReviewStore::new(f.common_dir.join("lens"), &f.worktree, &f.common_dir).await,
            Err(StoreError::StateDirInsideRepository(_))
        ));
        assert!(matches!(
            AtomicJsonReviewStore::new(PathBuf::from("relative/state"), &f.worktree, &f.common_dir)
                .await,
            Err(StoreError::RelativeStateDirectory(_))
        ));
        let relative_override_in_wt = resolve_state_dir(
            f.worktree.as_path(),
            Some(Path::new("nested/state")),
            None,
            None,
        )
        .unwrap();
        assert!(matches!(
            AtomicJsonReviewStore::new(relative_override_in_wt, &f.worktree, &f.common_dir).await,
            Err(StoreError::StateDirInsideRepository(_))
        ));
    }

    #[tokio::test]
    async fn traversal_through_nonexistent_segments_into_repo_then_rejected_without_creating_dirs()
    {
        let f = StoreFixture::new("dotdot-nonexistent");
        let base_name = f.base.file_name().unwrap();
        let wt_cases = [
            f.base.join("nonexistent/../wt/polluted"),
            f.base
                .join("nonexistent/../../")
                .join(base_name)
                .join("wt/polluted"),
        ];
        let common_cases = [
            f.base.join("nonexistent/../common/polluted"),
            f.base
                .join("nonexistent/../../")
                .join(base_name)
                .join("common/polluted"),
        ];

        for candidate in wt_cases.into_iter().chain(common_cases) {
            assert!(matches!(
                AtomicJsonReviewStore::new(candidate, &f.worktree, &f.common_dir).await,
                Err(StoreError::StateDirInsideRepository(_))
            ));
        }
        assert!(!f.base.join("nonexistent").exists());
        assert!(!f.worktree.as_path().join("polluted").exists());
        assert!(!f.common_dir.join("polluted").exists());
    }

    #[tokio::test]
    async fn traversal_through_symlink_to_repo_subdir_then_rejected_without_creating_polluted_dir()
    {
        use std::os::unix::fs::symlink;

        let f = StoreFixture::new("symlink-dotdot-polluted");
        let wt_sub = f.worktree.as_path().join("sub");
        let common_sub = f.common_dir.join("sub");
        fs::create_dir_all(&wt_sub).unwrap();
        fs::create_dir_all(&common_sub).unwrap();
        let wt_link = f.base.join("wt-link");
        let common_link = f.base.join("common-link");
        symlink(&wt_sub, &wt_link).unwrap();
        symlink(&common_sub, &common_link).unwrap();

        assert!(matches!(
            AtomicJsonReviewStore::new(wt_link.join("../polluted"), &f.worktree, &f.common_dir)
                .await,
            Err(StoreError::StateDirInsideRepository(_))
        ));
        assert!(matches!(
            AtomicJsonReviewStore::new(common_link.join("../polluted"), &f.worktree, &f.common_dir)
                .await,
            Err(StoreError::StateDirInsideRepository(_))
        ));
        assert!(!f.worktree.as_path().join("polluted").exists());
        assert!(!f.common_dir.join("polluted").exists());
    }

    #[tokio::test]
    async fn traversal_through_symlink_to_repo_parent_then_rejected_without_changing_permissions() {
        use std::os::unix::fs::symlink;

        let f = StoreFixture::new("symlink-dotdot-perms");
        fs::set_permissions(f.worktree.as_path(), Permissions::from_mode(0o755)).unwrap();
        fs::set_permissions(&f.common_dir, Permissions::from_mode(0o755)).unwrap();
        let wt_sub = f.worktree.as_path().join("sub");
        let common_sub = f.common_dir.join("sub");
        fs::create_dir_all(&wt_sub).unwrap();
        fs::create_dir_all(&common_sub).unwrap();
        let wt_link = f.base.join("wt-link");
        let common_link = f.base.join("common-link");
        symlink(&wt_sub, &wt_link).unwrap();
        symlink(&common_sub, &common_link).unwrap();

        assert!(matches!(
            AtomicJsonReviewStore::new(wt_link.join(".."), &f.worktree, &f.common_dir).await,
            Err(StoreError::StateDirInsideRepository(_))
        ));
        assert!(matches!(
            AtomicJsonReviewStore::new(common_link.join(".."), &f.worktree, &f.common_dir).await,
            Err(StoreError::StateDirInsideRepository(_))
        ));
        assert_eq!(
            fs::symlink_metadata(f.worktree.as_path())
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o755
        );
        assert_eq!(
            fs::symlink_metadata(&f.common_dir)
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o755
        );
    }

    #[tokio::test]
    async fn read_only_state_dir_then_fails_and_preserves_mode_0500() {
        let f = StoreFixture::new("readonly-dir");
        fs::create_dir_all(&f.state_dir).unwrap();
        fs::set_permissions(&f.state_dir, Permissions::from_mode(0o500)).unwrap();

        let err = AtomicJsonReviewStore::new(f.state_dir.clone(), &f.worktree, &f.common_dir).await;
        assert!(matches!(err, Err(StoreError::PermissionError { .. })));
        assert_eq!(
            fs::symlink_metadata(&f.state_dir)
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o500
        );
        fs::set_permissions(&f.state_dir, Permissions::from_mode(0o700)).unwrap();
    }

    #[tokio::test]
    async fn symlink_state_path_then_rejected_as_unsafe_state_path() {
        use std::os::unix::fs::symlink;

        let f = StoreFixture::new("symlink-state");
        let real_dir = f.base.join("real-state");
        fs::create_dir_all(&real_dir).unwrap();
        symlink(&real_dir, &f.state_dir).unwrap();

        let err = AtomicJsonReviewStore::new(f.state_dir.clone(), &f.worktree, &f.common_dir).await;
        assert!(matches!(err, Err(StoreError::UnsafeStatePath(_))));
    }

    #[tokio::test]
    async fn symlink_state_path_with_trailing_slash_or_dot_then_rejected_without_changing_permissions(
    ) {
        use std::os::unix::fs::symlink;

        let f = StoreFixture::new("symlink-trailing-slash-dot");
        let real_dir = f.base.join("real-state");
        fs::create_dir_all(&real_dir).unwrap();
        fs::set_permissions(&real_dir, Permissions::from_mode(0o755)).unwrap();
        symlink(&real_dir, &f.state_dir).unwrap();

        let trailing_slash = PathBuf::from(format!("{}/", f.state_dir.display()));
        let trailing_dot = f.state_dir.join(".");

        for candidate in [trailing_slash, trailing_dot] {
            let err = AtomicJsonReviewStore::new(candidate, &f.worktree, &f.common_dir).await;
            assert!(matches!(err, Err(StoreError::UnsafeStatePath(_))));
        }
        assert_eq!(
            fs::symlink_metadata(&real_dir)
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o755
        );
    }

    #[tokio::test]
    async fn symlink_state_path_via_nonexistent_parent_traversal_then_rejected_without_changing_permissions(
    ) {
        use std::os::unix::fs::symlink;

        let f = StoreFixture::new("symlink-nonexistent-dotdot");
        let real_dir = f.base.join("real-state");
        fs::create_dir_all(&real_dir).unwrap();
        fs::set_permissions(&real_dir, Permissions::from_mode(0o755)).unwrap();
        symlink(&real_dir, &f.state_dir).unwrap();

        let candidate = f.base.join("nonexistent/../state");
        let err = AtomicJsonReviewStore::new(candidate, &f.worktree, &f.common_dir).await;
        assert!(matches!(err, Err(StoreError::UnsafeStatePath(_))));
        assert!(!f.base.join("nonexistent").exists());
        assert_eq!(
            fs::symlink_metadata(&real_dir)
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o755
        );
    }

    #[tokio::test]
    async fn save_and_load_then_enforce_owner_only_permissions_and_round_trip() {
        let f = StoreFixture::new("permissions");
        fs::create_dir_all(&f.state_dir).unwrap();
        fs::set_permissions(&f.state_dir, Permissions::from_mode(0o755)).unwrap();
        let store = AtomicJsonReviewStore::new(f.state_dir.clone(), &f.worktree, &f.common_dir)
            .await
            .unwrap();
        assert_eq!(
            fs::metadata(&f.state_dir).unwrap().permissions().mode() & 0o777,
            0o700
        );

        let branch = BranchKey::named("refs/heads/main").unwrap();
        let mut record = ReviewRecord::new(&f.worktree, branch.clone());
        record
            .section_orders
            .insert("docs/a.md".into(), vec![SectionKey::preamble()]);
        store.save(&f.worktree, &record).await.unwrap();

        let path = store.record_path(&f.worktree, &branch);
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(store.load(&f.worktree, &branch).await.unwrap(), record);
    }

    #[tokio::test]
    async fn corrupt_json_and_unsupported_schema_then_fail_loudly_without_truncating() {
        let f = StoreFixture::new("corrupt");
        let store = AtomicJsonReviewStore::new(f.state_dir.clone(), &f.worktree, &f.common_dir)
            .await
            .unwrap();
        let branch = BranchKey::detached();
        let path = store.record_path(&f.worktree, &branch);

        let corrupt = "{not valid json";
        fs::write(&path, corrupt).unwrap();
        assert!(matches!(
            store.load(&f.worktree, &branch).await,
            Err(StoreError::Corrupt { .. })
        ));
        assert_eq!(fs::read_to_string(&path).unwrap(), corrupt);

        let future = r#"{"schema_version":99,"worktree":"/x","branch":"HEAD@detached","sections":{},"section_orders":{},"comments":[]}"#;
        fs::write(&path, future).unwrap();
        assert!(matches!(
            store.load(&f.worktree, &branch).await,
            Err(StoreError::UnsupportedSchemaVersion {
                found: 99,
                expected: 1,
                ..
            })
        ));
        assert_eq!(fs::read_to_string(&path).unwrap(), future);
    }

    #[tokio::test]
    async fn unreadable_record_file_then_returns_permission_error_without_truncating() {
        let f = StoreFixture::new("unreadable-record");
        let store = AtomicJsonReviewStore::new(f.state_dir.clone(), &f.worktree, &f.common_dir)
            .await
            .unwrap();
        let branch = BranchKey::named("refs/heads/unreadable").unwrap();
        let path = store.record_path(&f.worktree, &branch);

        let content = r#"{"schema_version":1,"sentinel":"keep"}"#;
        fs::write(&path, content).unwrap();
        fs::set_permissions(&path, Permissions::from_mode(0o000)).unwrap();

        let result = store.load(&f.worktree, &branch).await;
        fs::set_permissions(&path, Permissions::from_mode(0o600)).unwrap();

        assert!(matches!(result, Err(StoreError::PermissionError { .. })));
        assert_eq!(fs::read_to_string(&path).unwrap(), content);
    }

    #[tokio::test]
    async fn symlink_record_file_then_returns_unsafe_state_path() {
        use std::os::unix::fs::symlink;

        let f = StoreFixture::new("symlink-record");
        let store = AtomicJsonReviewStore::new(f.state_dir.clone(), &f.worktree, &f.common_dir)
            .await
            .unwrap();
        let branch = BranchKey::named("refs/heads/symlink").unwrap();
        let path = store.record_path(&f.worktree, &branch);
        let target = f.base.join("outside.json");
        fs::write(&target, "{}").unwrap();
        symlink(&target, &path).unwrap();

        assert!(matches!(
            store.load(&f.worktree, &branch).await,
            Err(StoreError::UnsafeStatePath(_))
        ));
    }

    #[test]
    fn record_key_hex_then_hashes_os_bytes_and_separates_detached_from_named() {
        let f = StoreFixture::new("key-separation");
        let detached = record_key_hex(&f.worktree, &BranchKey::detached());
        let named = record_key_hex(
            &f.worktree,
            &BranchKey::named("refs/heads/HEAD@detached").unwrap(),
        );
        assert_ne!(detached, named);
        let mut expected = Sha256::new();
        expected.update(f.worktree.as_path().as_os_str().as_bytes());
        expected.update([0u8]);
        expected.update(b"HEAD@detached");
        assert_eq!(detached, format!("{:x}", expected.finalize()));
    }
}
