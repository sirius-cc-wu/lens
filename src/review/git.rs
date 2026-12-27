use std::{
    collections::HashSet,
    ffi::OsString,
    fs,
    future::Future,
    os::unix::ffi::OsStringExt,
    path::{Path, PathBuf},
    pin::Pin,
    process::{Output, Stdio},
};

use tokio::{
    io::AsyncReadExt,
    process::{ChildStderr, Command},
};

use super::{
    containment::is_visible_untracked_regular_file,
    types::{BranchKey, ChangedFile, CommitSha, FileStatus, WorktreeRoot},
    BaseObject, BaseUnavailableReason, GitError, GitPort, WorktreeIdentity, WorktreeSnapshot,
};

const REGULAR_FILE_MODE: &str = "100644";
const EXECUTABLE_FILE_MODE: &str = "100755";
const TREE_MODE: &str = "040000";
const SYMLINK_MODE: &str = "120000";
const SUBMODULE_MODE: &str = "160000";
const MAX_STDERR_CAPTURE_BYTES: usize = 4096;
const DEFAULT_BASE_CANDIDATES: [(&str, &str); 4] = [
    ("refs/remotes/origin/main", "origin/main"),
    ("refs/heads/main", "main"),
    ("refs/remotes/origin/master", "origin/master"),
    ("refs/heads/master", "master"),
];

pub(crate) struct GitCliAdapter;

impl GitPort for GitCliAdapter {
    fn inspect_worktree<'a>(
        &'a self,
        invocation_directory: &'a Path,
        target: Option<&'a Path>,
        explicit_base: Option<&'a str>,
    ) -> Pin<Box<dyn Future<Output = Result<WorktreeSnapshot, GitError>> + Send + 'a>> {
        Box::pin(inspect_worktree_impl(
            invocation_directory,
            target,
            explicit_base,
        ))
    }

    fn inspect_worktree_identity<'a>(
        &'a self,
        invocation_directory: &'a Path,
        target: Option<&'a Path>,
    ) -> Pin<Box<dyn Future<Output = Result<WorktreeIdentity, GitError>> + Send + 'a>> {
        Box::pin(inspect_worktree_identity_impl(invocation_directory, target))
    }

    fn current_branch<'a>(
        &'a self,
        worktree: &'a Path,
    ) -> Pin<Box<dyn Future<Output = Result<BranchKey, GitError>> + Send + 'a>> {
        Box::pin(resolve_branch_key(worktree))
    }

    fn read_base_text<'a>(
        &'a self,
        root: &'a WorktreeRoot,
        merge_base: &'a CommitSha,
        path: &'a str,
        max_bytes: usize,
    ) -> Pin<Box<dyn Future<Output = Result<BaseObject, GitError>> + Send + 'a>> {
        Box::pin(read_base_text_impl(root, merge_base, path, max_bytes))
    }
}

struct WorktreeHeader {
    worktree: WorktreeRoot,
    git_common_dir: PathBuf,
    branch: BranchKey,
}

async fn resolve_worktree_header(
    invocation_directory: &Path,
    target: Option<&Path>,
) -> Result<WorktreeHeader, GitError> {
    let inv_dir = invocation_directory.to_path_buf();
    let target_owned = target.map(Path::to_path_buf);
    let dir = tokio::task::spawn_blocking(move || {
        normalize_target_directory(&inv_dir, target_owned.as_deref())
    })
    .await
    .map_err(|e| GitError::CommandFailed(e.to_string()))??;

    let is_bare_out = git_in(&dir, &["rev-parse", "--is-bare-repository"]).await?;
    if !is_bare_out.status.success() {
        return Err(GitError::NotAWorktree(dir.display().to_string()));
    }
    let is_bare = String::from_utf8(is_bare_out.stdout)
        .map_err(|e| GitError::InvalidOutput(e.to_string()))?;
    if is_bare.trim() == "true" {
        return Err(GitError::BareRepository(dir.display().to_string()));
    }

    let toplevel_out = git_in(&dir, &["rev-parse", "--show-toplevel"]).await?;
    if !toplevel_out.status.success() {
        return Err(GitError::NotAWorktree(dir.display().to_string()));
    }
    let toplevel_path = os_path_from_git_bytes(&toplevel_out.stdout);
    let worktree = tokio::task::spawn_blocking(move || WorktreeRoot::new(toplevel_path))
        .await
        .map_err(|e| GitError::CommandFailed(e.to_string()))?
        .map_err(|e| GitError::InvalidOutput(e.to_string()))?;
    let root = worktree.as_path();

    let common_raw = git_bytes(root, &["rev-parse", "--git-common-dir"]).await?;
    let common_path = os_path_from_git_bytes(&common_raw);
    let git_common_dir = if common_path.is_absolute() {
        common_path
    } else {
        root.join(common_path)
    };
    let canonical_target = git_common_dir.clone();
    let git_common_dir = tokio::task::spawn_blocking(move || {
        fs::canonicalize(&canonical_target).unwrap_or(canonical_target)
    })
    .await
    .map_err(|e| GitError::CommandFailed(e.to_string()))?;

    let branch = resolve_branch_key(root).await?;
    Ok(WorktreeHeader {
        worktree,
        git_common_dir,
        branch,
    })
}

async fn inspect_worktree_identity_impl(
    invocation_directory: &Path,
    target: Option<&Path>,
) -> Result<WorktreeIdentity, GitError> {
    let header = resolve_worktree_header(invocation_directory, target).await?;
    let root = header.worktree.as_path();
    let tracked_paths = list_tracked_paths(root).await?;
    let visible_untracked_paths = list_visible_untracked_paths(&header.worktree).await?;
    Ok(WorktreeIdentity {
        worktree: header.worktree,
        git_common_dir: header.git_common_dir,
        branch: header.branch,
        tracked_paths,
        visible_untracked_paths,
    })
}

async fn inspect_worktree_impl(
    invocation_directory: &Path,
    target: Option<&Path>,
    explicit_base: Option<&str>,
) -> Result<WorktreeSnapshot, GitError> {
    let header = resolve_worktree_header(invocation_directory, target).await?;
    let root = header.worktree.as_path();

    let head_out = git_in(root, &["rev-parse", "--verify", "HEAD"]).await?;
    if !head_out.status.success() {
        return Err(GitError::UnbornHead(header.worktree.to_string()));
    }
    let head_raw =
        String::from_utf8(head_out.stdout).map_err(|e| GitError::InvalidOutput(e.to_string()))?;
    let head_sha = parse_sha(&head_raw)?;
    let (base, base_sha) = resolve_base(root, explicit_base).await?;
    let merge_base = resolve_merge_base(root, &base, &base_sha, &head_sha).await?;
    let tracked_paths = list_tracked_paths(root).await?;
    let (changed_files, visible_untracked_paths) =
        collect_changed_files(&header.worktree, &merge_base).await?;

    Ok(WorktreeSnapshot {
        worktree: header.worktree,
        git_common_dir: header.git_common_dir,
        branch: header.branch,
        base,
        merge_base,
        head_sha,
        tracked_paths,
        visible_untracked_paths,
        changed_files,
    })
}

fn os_path_from_git_bytes(mut bytes: &[u8]) -> PathBuf {
    while let Some((&last, rest)) = bytes.split_last() {
        if last == b'\n' || last == b'\r' {
            bytes = rest;
        } else {
            break;
        }
    }
    PathBuf::from(OsString::from_vec(bytes.to_vec()))
}

fn normalize_target_directory(
    invocation_directory: &Path,
    target: Option<&Path>,
) -> Result<PathBuf, GitError> {
    let resolved = match target {
        Some(path) if path.is_absolute() => path.to_path_buf(),
        Some(path) => invocation_directory.join(path),
        None => invocation_directory.to_path_buf(),
    };
    let invalid = |reason: String| GitError::InvalidPath {
        path: resolved.display().to_string(),
        reason,
    };
    let metadata = fs::metadata(&resolved).map_err(|e| invalid(e.to_string()))?;
    if metadata.is_file() {
        fs::File::open(&resolved).map_err(|e| invalid(e.to_string()))?;
        return Ok(resolved
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from(".")));
    }
    if metadata.is_dir() {
        fs::read_dir(&resolved).map_err(|e| invalid(e.to_string()))?;
        return Ok(resolved);
    }
    Err(invalid("not a regular file or directory".to_owned()))
}

async fn resolve_branch_key(root: &Path) -> Result<BranchKey, GitError> {
    let output = git_in(root, &["symbolic-ref", "--quiet", "HEAD"]).await?;
    if output.status.success() {
        let full_ref =
            String::from_utf8(output.stdout).map_err(|e| GitError::InvalidOutput(e.to_string()))?;
        BranchKey::named(full_ref.trim()).map_err(|e| GitError::InvalidOutput(e.to_string()))
    } else {
        Ok(BranchKey::detached())
    }
}

async fn resolve_base(
    root: &Path,
    explicit_base: Option<&str>,
) -> Result<(String, CommitSha), GitError> {
    if let Some(reference) = explicit_base {
        let sha = resolve_commit_ref(root, reference)
            .await?
            .ok_or_else(|| GitError::UnresolvableBase(reference.to_owned()))?;
        return Ok((reference.to_owned(), sha));
    }
    let origin_head = git_in(
        root,
        &["symbolic-ref", "--quiet", "refs/remotes/origin/HEAD"],
    )
    .await?;
    if origin_head.status.success() {
        if let Ok(target_ref) = String::from_utf8(origin_head.stdout) {
            let trimmed = target_ref.trim();
            if let Some(sha) = resolve_commit_ref(root, trimmed).await? {
                let display = trimmed
                    .strip_prefix("refs/remotes/")
                    .or_else(|| trimmed.strip_prefix("refs/heads/"))
                    .unwrap_or(trimmed);
                return Ok((display.to_owned(), sha));
            }
        }
    }
    for (qualified, display) in DEFAULT_BASE_CANDIDATES {
        if let Some(sha) = resolve_commit_ref(root, qualified).await? {
            return Ok((display.to_owned(), sha));
        }
    }
    Err(GitError::NoDefaultBase)
}

async fn resolve_commit_ref(root: &Path, reference: &str) -> Result<Option<CommitSha>, GitError> {
    let target = format!("{reference}^{{commit}}");
    let output = git_in(
        root,
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            "--end-of-options",
            &target,
        ],
    )
    .await?;
    if !output.status.success() {
        return Ok(None);
    }
    let text =
        String::from_utf8(output.stdout).map_err(|e| GitError::InvalidOutput(e.to_string()))?;
    parse_sha(&text).map(Some)
}

async fn resolve_merge_base(
    root: &Path,
    base: &str,
    base_sha: &CommitSha,
    head_sha: &CommitSha,
) -> Result<CommitSha, GitError> {
    let output = git_in(root, &["merge-base", base_sha.as_str(), head_sha.as_str()]).await?;
    if !output.status.success() {
        return Err(GitError::NoMergeBase {
            base: base.to_owned(),
            head: head_sha.as_str().to_owned(),
        });
    }
    let text =
        String::from_utf8(output.stdout).map_err(|e| GitError::InvalidOutput(e.to_string()))?;
    parse_sha(&text)
}

fn parse_sha(raw: &str) -> Result<CommitSha, GitError> {
    CommitSha::new(raw.trim()).map_err(|e| GitError::InvalidOutput(e.to_string()))
}

async fn list_tracked_paths(root: &Path) -> Result<HashSet<String>, GitError> {
    let output = git_bytes(root, &["ls-files", "-z", "-s"]).await?;
    let mut tracked = HashSet::new();
    for entry in output.split(|b| *b == 0).filter(|e| !e.is_empty()) {
        let Some(tab) = entry.iter().position(|b| *b == b'\t') else {
            continue;
        };
        let mode = entry[..tab]
            .split(|b| *b == b' ')
            .next()
            .and_then(|b| std::str::from_utf8(b).ok())
            .unwrap_or_default();
        if !is_special_mode(mode) {
            if let Ok(path) = std::str::from_utf8(&entry[tab + 1..]) {
                tracked.insert(path.to_owned());
            }
        }
    }
    Ok(tracked)
}

async fn list_visible_untracked_paths(
    worktree: &WorktreeRoot,
) -> Result<HashSet<String>, GitError> {
    let untracked = git_bytes(
        worktree.as_path(),
        &["ls-files", "-z", "--others", "--exclude-standard"],
    )
    .await?;
    let candidates: Vec<String> = untracked
        .split(|b| *b == 0)
        .filter(|e| !e.is_empty())
        .filter_map(|b| std::str::from_utf8(b).ok())
        .map(str::to_owned)
        .collect();
    let worktree_owned = worktree.clone();
    tokio::task::spawn_blocking(move || {
        candidates
            .into_iter()
            .filter(|path| is_visible_untracked_regular_file(&worktree_owned, path))
            .collect()
    })
    .await
    .map_err(|e| GitError::CommandFailed(e.to_string()))
}

async fn collect_changed_files(
    worktree: &WorktreeRoot,
    merge_base: &CommitSha,
) -> Result<(Vec<ChangedFile>, HashSet<String>), GitError> {
    let root = worktree.as_path();
    let diff_bytes = git_bytes(
        root,
        &["diff", "-z", "--raw", "-M", merge_base.as_str(), "--"],
    )
    .await?;
    let mut files = parse_raw_diff_z(&diff_bytes);
    let mut seen: HashSet<String> = files.iter().map(|f| f.path.clone()).collect();
    let visible_untracked_paths = list_visible_untracked_paths(worktree).await?;

    for path in &visible_untracked_paths {
        if seen.insert(path.clone()) {
            files.push(ChangedFile {
                path: path.clone(),
                status: FileStatus::Added,
            });
        }
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));
    Ok((files, visible_untracked_paths))
}

fn parse_diff_entry<'a, P: FnMut(&u8) -> bool>(
    header: &[u8],
    fields: &mut std::slice::Split<'a, u8, P>,
) -> Option<ChangedFile> {
    let rest = std::str::from_utf8(header).ok()?.strip_prefix(':')?;
    let mut parts = rest.split_whitespace();
    let (old_mode, new_mode, _, _, status) = (
        parts.next()?,
        parts.next()?,
        parts.next()?,
        parts.next()?,
        parts.next()?,
    );
    match status.as_bytes().first().copied() {
        Some(b'A') => {
            let path = next_utf8(fields)?;
            (!is_special_mode(new_mode)).then(|| ChangedFile {
                path: path.into(),
                status: FileStatus::Added,
            })
        }
        Some(b'D') => {
            let path = next_utf8(fields)?;
            (!is_special_mode(old_mode)).then(|| ChangedFile {
                path: path.into(),
                status: FileStatus::Deleted,
            })
        }
        Some(b'M' | b'T' | b'U') => {
            let path = next_utf8(fields)?;
            (!is_special_mode(new_mode)).then(|| ChangedFile {
                path: path.into(),
                status: FileStatus::Modified,
            })
        }
        Some(b'R') => {
            let (old_path, new_path) = (next_utf8(fields), next_utf8(fields));
            let (Some(old_path), Some(new_path)) = (old_path, new_path) else {
                return None;
            };
            (!is_special_mode(old_mode) && !is_special_mode(new_mode)).then(|| ChangedFile {
                path: new_path.into(),
                status: FileStatus::Renamed {
                    old_path: old_path.into(),
                },
            })
        }
        Some(b'C') => {
            let _ = fields.next();
            let new_path = next_utf8(fields)?;
            (!is_special_mode(new_mode)).then(|| ChangedFile {
                path: new_path.into(),
                status: FileStatus::Added,
            })
        }
        _ => {
            let _ = fields.next();
            None
        }
    }
}

fn parse_raw_diff_z(bytes: &[u8]) -> Vec<ChangedFile> {
    let mut fields = bytes.split(|b| *b == 0);
    let mut result = Vec::new();
    while let Some(header) = fields.next() {
        if let Some(entry) = parse_diff_entry(header, &mut fields) {
            result.push(entry);
        }
    }
    result
}

fn next_utf8<'a, P: FnMut(&u8) -> bool>(
    fields: &mut std::slice::Split<'a, u8, P>,
) -> Option<&'a str> {
    fields.next().and_then(|b| std::str::from_utf8(b).ok())
}

fn is_special_mode(mode: &str) -> bool {
    mode == SYMLINK_MODE || mode == SUBMODULE_MODE
}

fn is_regular_file_mode(mode: &str) -> bool {
    mode == REGULAR_FILE_MODE || mode == EXECUTABLE_FILE_MODE
}

struct LsTreeEntry {
    mode: String,
    object_type: String,
    oid: String,
}

fn parse_ls_tree_entry(stdout: &[u8]) -> Result<Option<LsTreeEntry>, GitError> {
    let Some(first) = stdout.split(|b| *b == 0).find(|entry| !entry.is_empty()) else {
        return Ok(None);
    };
    let Some(tab) = first.iter().position(|b| *b == b'\t') else {
        return Err(GitError::InvalidOutput(
            "ls-tree entry missing tab delimiter".to_owned(),
        ));
    };
    let meta =
        std::str::from_utf8(&first[..tab]).map_err(|e| GitError::InvalidOutput(e.to_string()))?;
    let mut parts = meta.split_whitespace();
    let (Some(mode), Some(object_type), Some(oid)) = (parts.next(), parts.next(), parts.next())
    else {
        return Err(GitError::InvalidOutput(
            "ls-tree entry missing mode, type, or object id".to_owned(),
        ));
    };
    Ok(Some(LsTreeEntry {
        mode: mode.to_owned(),
        object_type: object_type.to_owned(),
        oid: oid.to_owned(),
    }))
}

async fn drain_capped_stderr(mut stderr: ChildStderr) -> Vec<u8> {
    let mut captured = Vec::new();
    let mut chunk = [0u8; 4096];
    while let Ok(read) = stderr.read(&mut chunk).await {
        if read == 0 {
            break;
        }
        let remaining = MAX_STDERR_CAPTURE_BYTES.saturating_sub(captured.len());
        captured.extend_from_slice(&chunk[..read.min(remaining)]);
    }
    captured
}

async fn read_base_text_impl(
    root: &WorktreeRoot,
    merge_base: &CommitSha,
    path: &str,
    max_bytes: usize,
) -> Result<BaseObject, GitError> {
    let dir = root.as_path();
    let ls_out = Command::new("git")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .arg("--literal-pathspecs")
        .arg("-C")
        .arg(dir)
        .args(["ls-tree", "-z", merge_base.as_str(), "--", path])
        .output()
        .await
        .map_err(|e| GitError::CommandFailed(e.to_string()))?;
    if !ls_out.status.success() {
        return Err(GitError::CommandFailed(
            String::from_utf8_lossy(&ls_out.stderr).trim().to_owned(),
        ));
    }
    let Some(entry) = parse_ls_tree_entry(&ls_out.stdout)? else {
        return Ok(BaseObject::Absent);
    };
    if entry.mode == TREE_MODE && entry.object_type == "tree" {
        return Ok(BaseObject::Absent);
    }
    if !is_regular_file_mode(&entry.mode) || entry.object_type != "blob" {
        return Ok(BaseObject::Unavailable(BaseUnavailableReason::NonRegular));
    }

    let size_out = git_bytes(dir, &["cat-file", "-s", &entry.oid]).await?;
    let size_text =
        String::from_utf8(size_out).map_err(|e| GitError::InvalidOutput(e.to_string()))?;
    let byte_size: u64 = size_text
        .trim()
        .parse()
        .map_err(|e| GitError::InvalidOutput(format!("invalid blob size: {e}")))?;
    if byte_size > max_bytes as u64 {
        return Ok(BaseObject::Unavailable(BaseUnavailableReason::Oversized));
    }

    let mut child = Command::new("git")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .arg("-C")
        .arg(dir)
        .args(["cat-file", "blob", &entry.oid])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| GitError::CommandFailed(e.to_string()))?;

    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| GitError::CommandFailed("missing git cat-file stdout".to_owned()))?;
    let stderr = child
        .stderr
        .take()
        .ok_or_else(|| GitError::CommandFailed("missing git cat-file stderr".to_owned()))?;
    let err_task = tokio::spawn(drain_capped_stderr(stderr));
    let limit = (max_bytes as u64).saturating_add(1);
    let mut buffer = Vec::new();
    let read_result = stdout.take(limit).read_to_end(&mut buffer).await;
    if buffer.len() > max_bytes {
        let _ = child.kill().await;
        let _ = child.wait().await;
        let _ = err_task.await;
        return Ok(BaseObject::Unavailable(BaseUnavailableReason::Oversized));
    }
    if let Err(err) = read_result {
        let _ = child.kill().await;
        let _ = child.wait().await;
        let _ = err_task.await;
        return Err(GitError::CommandFailed(err.to_string()));
    }
    let status = child
        .wait()
        .await
        .map_err(|e| GitError::CommandFailed(e.to_string()))?;
    let err_buf = err_task.await.unwrap_or_default();
    if !status.success() {
        return Err(GitError::CommandFailed(
            String::from_utf8_lossy(&err_buf).trim().to_owned(),
        ));
    }
    if buffer.contains(&0) {
        return Ok(BaseObject::Unavailable(BaseUnavailableReason::Binary));
    }
    match String::from_utf8(buffer) {
        Ok(text) => Ok(BaseObject::Utf8Text(text)),
        Err(_) => Ok(BaseObject::Unavailable(BaseUnavailableReason::Binary)),
    }
}

async fn git_in(dir: &Path, args: &[&str]) -> Result<Output, GitError> {
    Command::new("git")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .await
        .map_err(|e| GitError::CommandFailed(e.to_string()))
}

async fn git_bytes(dir: &Path, args: &[&str]) -> Result<Vec<u8>, GitError> {
    let output = git_in(dir, args).await?;
    if !output.status.success() {
        return Err(GitError::CommandFailed(
            String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        ));
    }
    Ok(output.stdout)
}

#[cfg(test)]
#[path = "git_tests.rs"]
mod tests;
