use std::{
    collections::HashSet,
    ffi::OsString,
    fs,
    future::Future,
    os::unix::ffi::OsStringExt,
    path::{Path, PathBuf},
    pin::Pin,
    process::Output,
};

use thiserror::Error;
use tokio::process::Command;

use super::{
    containment::is_visible_untracked_regular_file,
    types::{BranchKey, ChangedFile, CommitSha, FileStatus, WorktreeRoot},
    GitPort, WorktreeIdentity, WorktreeSnapshot,
};

const SYMLINK_MODE: &str = "120000";
const SUBMODULE_MODE: &str = "160000";
const DEFAULT_BASE_CANDIDATES: [(&str, &str); 4] = [
    ("refs/remotes/origin/main", "origin/main"),
    ("refs/heads/main", "main"),
    ("refs/remotes/origin/master", "origin/master"),
    ("refs/heads/master", "master"),
];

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

fn parse_raw_diff_z(bytes: &[u8]) -> Vec<ChangedFile> {
    let mut fields = bytes.split(|b| *b == 0);
    let mut result = Vec::new();
    while let Some(header) = fields.next() {
        let Some(rest) = std::str::from_utf8(header)
            .ok()
            .and_then(|s| s.strip_prefix(':'))
        else {
            continue;
        };
        let mut parts = rest.split_whitespace();
        let (Some(old_mode), Some(new_mode), Some(_), Some(_), Some(status)) = (
            parts.next(),
            parts.next(),
            parts.next(),
            parts.next(),
            parts.next(),
        ) else {
            continue;
        };
        match status.as_bytes().first().copied() {
            Some(b'A') => {
                if let Some(p) = next_utf8(&mut fields) {
                    if !is_special_mode(new_mode) {
                        result.push(ChangedFile {
                            path: p.into(),
                            status: FileStatus::Added,
                        });
                    }
                }
            }
            Some(b'D') => {
                if let Some(p) = next_utf8(&mut fields) {
                    if !is_special_mode(old_mode) {
                        result.push(ChangedFile {
                            path: p.into(),
                            status: FileStatus::Deleted,
                        });
                    }
                }
            }
            Some(b'M' | b'T' | b'U') => {
                if let Some(p) = next_utf8(&mut fields) {
                    if !is_special_mode(new_mode) {
                        result.push(ChangedFile {
                            path: p.into(),
                            status: FileStatus::Modified,
                        });
                    }
                }
            }
            Some(b'R') => {
                if let (Some(old_path), Some(new_path)) =
                    (next_utf8(&mut fields), next_utf8(&mut fields))
                {
                    if !is_special_mode(old_mode) && !is_special_mode(new_mode) {
                        result.push(ChangedFile {
                            path: new_path.into(),
                            status: FileStatus::Renamed {
                                old_path: old_path.into(),
                            },
                        });
                    }
                }
            }
            Some(b'C') => {
                let _ = fields.next();
                if let Some(new_path) = next_utf8(&mut fields) {
                    if !is_special_mode(new_mode) {
                        result.push(ChangedFile {
                            path: new_path.into(),
                            status: FileStatus::Added,
                        });
                    }
                }
            }
            _ => {
                let _ = fields.next();
            }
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
mod tests {
    use std::{fs, os::unix::fs::symlink, path::PathBuf, process::Command};

    use super::*;

    struct GitFixture {
        root: PathBuf,
    }

    impl GitFixture {
        fn new(name: &str) -> Self {
            let root =
                std::env::temp_dir().join(format!("lens-review-git-{}-{name}", std::process::id()));
            let _ = fs::remove_dir_all(&root);
            fs::create_dir_all(&root).unwrap();
            let f = Self { root };
            f.git(&["init", "-b", "main"]);
            f.git(&["config", "user.name", "Lens Test"]);
            f.git(&["config", "user.email", "lens-test@example.com"]);
            f.git(&["config", "commit.gpgsign", "false"]);
            f
        }

        fn git(&self, args: &[&str]) -> String {
            let out = Command::new("git")
                .arg("-C")
                .arg(&self.root)
                .args(args)
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "git {args:?} failed: {}",
                String::from_utf8_lossy(&out.stderr)
            );
            String::from_utf8_lossy(&out.stdout).into_owned()
        }

        fn write(&self, rel: &str, text: &str) -> PathBuf {
            let path = self.root.join(rel);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, text).unwrap();
            path
        }

        fn commit_all(&self, msg: &str) {
            self.git(&["add", "-A"]);
            self.git(&["commit", "-m", msg]);
        }
    }

    impl Drop for GitFixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    #[tokio::test]
    async fn file_path_argument_then_normalizes_to_parent_and_resolves_worktree() {
        let f = GitFixture::new("file-path");
        let doc = f.write("docs/spec.md", "# Spec\n");
        f.commit_all("initial");
        let snap = GitCliAdapter
            .inspect_worktree(&f.root, Some(&doc), None)
            .await
            .unwrap();
        assert_eq!(snap.worktree.as_path(), fs::canonicalize(&f.root).unwrap());
        assert_eq!(snap.base, "main");
        assert_eq!(snap.branch, BranchKey::named("refs/heads/main").unwrap());
    }

    #[tokio::test]
    async fn missing_or_non_worktree_or_bare_or_unborn_repo_then_fails_loudly() {
        let base = std::env::temp_dir().join(format!("lens-git-invalid-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let (missing, plain, bare, unborn) = (
            base.join("m"),
            base.join("p"),
            base.join("b"),
            base.join("u"),
        );
        for d in [&plain, &bare, &unborn] {
            fs::create_dir_all(d).unwrap();
        }
        Command::new("git")
            .args(["init", "--bare"])
            .arg(&bare)
            .status()
            .unwrap();
        Command::new("git")
            .args(["init", "-b", "main"])
            .arg(&unborn)
            .status()
            .unwrap();

        assert!(matches!(
            GitCliAdapter.inspect_worktree(&missing, None, None).await,
            Err(GitError::InvalidPath { .. })
        ));
        assert!(matches!(
            GitCliAdapter.inspect_worktree(&plain, None, None).await,
            Err(GitError::NotAWorktree(_))
        ));
        assert!(matches!(
            GitCliAdapter.inspect_worktree(&bare, None, None).await,
            Err(GitError::BareRepository(_))
        ));
        assert!(matches!(
            GitCliAdapter.inspect_worktree(&unborn, None, None).await,
            Err(GitError::UnbornHead(_))
        ));
        let _ = fs::remove_dir_all(&base);
    }

    #[tokio::test]
    async fn base_resolution_then_handles_bad_explicit_dangling_origin_head_and_precedence() {
        let f = GitFixture::new("base-resolution");
        f.write("README.md", "# Base\n");
        f.commit_all("initial");
        let head = f.git(&["rev-parse", "HEAD"]).trim().to_owned();
        f.git(&[
            "symbolic-ref",
            "refs/remotes/origin/HEAD",
            "refs/remotes/origin/deleted",
        ]);
        f.git(&["update-ref", "refs/remotes/origin/main", &head]);

        assert!(
            matches!(GitCliAdapter.inspect_worktree(&f.root, None, Some("bad")).await, Err(GitError::UnresolvableBase(ref r)) if r == "bad")
        );
        assert_eq!(
            GitCliAdapter
                .inspect_worktree(&f.root, None, None)
                .await
                .unwrap()
                .base,
            "origin/main"
        );
        f.git(&["update-ref", "refs/remotes/origin/develop", &head]);
        f.git(&[
            "symbolic-ref",
            "refs/remotes/origin/HEAD",
            "refs/remotes/origin/develop",
        ]);
        assert_eq!(
            GitCliAdapter
                .inspect_worktree(&f.root, None, None)
                .await
                .unwrap()
                .base,
            "origin/develop"
        );
        f.git(&["update-ref", "refs/heads/custom-base", &head]);
        assert_eq!(
            GitCliAdapter
                .inspect_worktree(&f.root, None, Some("custom-base"))
                .await
                .unwrap()
                .base,
            "custom-base"
        );
    }

    #[tokio::test]
    async fn no_default_base_candidate_then_reports_no_default_base() {
        let f = GitFixture::new("no-default-base");
        f.write("README.md", "# Topic\n");
        f.commit_all("initial");
        f.git(&["branch", "-m", "main", "topic"]);
        assert!(matches!(
            GitCliAdapter.inspect_worktree(&f.root, None, None).await,
            Err(GitError::NoDefaultBase)
        ));
    }

    #[tokio::test]
    async fn clean_worktree_at_base_then_reports_empty_changed_files() {
        let f = GitFixture::new("clean-worktree");
        f.write("README.md", "# Clean\n");
        f.commit_all("initial");
        let snap = GitCliAdapter
            .inspect_worktree(&f.root, None, Some("main"))
            .await
            .unwrap();
        assert!(snap.changed_files.is_empty());
        assert!(snap.visible_untracked_paths.is_empty());
    }

    #[tokio::test]
    async fn detached_head_and_named_head_at_detached_branch_then_distinguish_branch_keys() {
        let f = GitFixture::new("detached-head");
        f.write("README.md", "# Detached\n");
        f.commit_all("initial");
        f.git(&["checkout", "--detach", "HEAD"]);
        assert_eq!(
            GitCliAdapter
                .inspect_worktree(&f.root, None, Some("main"))
                .await
                .unwrap()
                .branch,
            BranchKey::Detached
        );
        f.git(&["checkout", "-b", "HEAD@detached"]);
        assert_eq!(
            GitCliAdapter
                .inspect_worktree(&f.root, None, Some("main"))
                .await
                .unwrap()
                .branch,
            BranchKey::named("refs/heads/HEAD@detached").unwrap()
        );
    }

    #[tokio::test]
    async fn diff_scope_then_excludes_deleted_symlinks_and_untracked_hidden_while_keeping_tracked_dotfiles(
    ) {
        let f = GitFixture::new("diff-scope");
        f.write("README.md", "# Start\n");
        f.write(".github/workflows/ci.yml", "name: ci\n");
        symlink("README.md", f.root.join("link.md")).unwrap();
        f.commit_all("initial");
        let base_sha = f.git(&["rev-parse", "HEAD"]).trim().to_owned();
        f.git(&["checkout", "-b", "feature"]);
        fs::remove_file(f.root.join("link.md")).unwrap();
        f.write(".github/workflows/ci.yml", "name: ci-updated\n");
        f.write(".hidden/secret.md", "hidden");
        f.write("docs/new.md", "# New\n");

        let snap = GitCliAdapter
            .inspect_worktree(&f.root, None, Some(&base_sha))
            .await
            .unwrap();
        let paths: Vec<&str> = snap.changed_files.iter().map(|e| e.path.as_str()).collect();
        assert!(paths.contains(&".github/workflows/ci.yml"));
        assert!(paths.contains(&"docs/new.md"));
        assert!(!paths.contains(&"link.md"));
        assert!(!paths.contains(&".hidden/secret.md"));
        assert!(snap.tracked_paths.contains(".github/workflows/ci.yml"));
        assert!(!snap.tracked_paths.contains("link.md"));
        assert!(snap.visible_untracked_paths.contains("docs/new.md"));
        assert!(!snap.visible_untracked_paths.contains(".hidden/secret.md"));
    }

    #[tokio::test]
    async fn gitignore_matched_untracked_file_then_excluded_from_changed_and_visible_untracked() {
        let f = GitFixture::new("gitignore-scope");
        f.write(".gitignore", "*.log\n");
        f.write("tracked.log", "tracked\n");
        f.git(&["add", ".gitignore"]);
        f.git(&["add", "-f", "tracked.log"]);
        f.git(&["commit", "-m", "initial"]);
        let base_sha = f.git(&["rev-parse", "HEAD"]).trim().to_owned();
        f.write("ignored.log", "secret\n");
        f.write("visible.md", "# Visible\n");

        let snap = GitCliAdapter
            .inspect_worktree(&f.root, None, Some(&base_sha))
            .await
            .unwrap();
        let paths: Vec<&str> = snap.changed_files.iter().map(|e| e.path.as_str()).collect();
        assert!(paths.contains(&"visible.md"));
        assert!(!paths.contains(&"ignored.log"));
        assert!(snap.visible_untracked_paths.contains("visible.md"));
        assert!(!snap.visible_untracked_paths.contains("ignored.log"));
        assert!(snap.tracked_paths.contains("tracked.log"));
    }

    #[test]
    fn raw_diff_parser_then_excludes_symlinks_submodules_and_maps_typechange_and_rename() {
        let payload = concat!(
            ":120000 000000 1111111 0000000 D\0old-link\0",
            ":160000 000000 1111111 0000000 D\0old-sub\0",
            ":120000 100644 1111111 2222222 T\0became-file.txt\0",
            ":100644 100644 1111111 2222222 R100\0old.md\0new.md\0",
        );
        let files = parse_raw_diff_z(payload.as_bytes());
        assert_eq!(files.len(), 2);
        assert_eq!(
            (files[0].path.as_str(), &files[0].status),
            ("became-file.txt", &FileStatus::Modified)
        );
        assert_eq!(
            (&files[1].path[..], &files[1].status),
            (
                "new.md",
                &FileStatus::Renamed {
                    old_path: "old.md".into()
                }
            )
        );
    }

    #[tokio::test]
    async fn unrelated_histories_then_reports_no_merge_base() {
        let f = GitFixture::new("orphan");
        f.write("README.md", "# Main\n");
        f.commit_all("initial");
        f.git(&["checkout", "--orphan", "other"]);
        f.write("OTHER.md", "# Other\n");
        f.commit_all("other root");
        assert!(matches!(
            GitCliAdapter
                .inspect_worktree(&f.root, None, Some("main"))
                .await,
            Err(GitError::NoMergeBase { .. })
        ));
    }
}
