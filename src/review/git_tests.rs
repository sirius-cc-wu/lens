use std::{fs, os::unix::fs::symlink, path::PathBuf, process::Command};

use super::*;
use crate::review::test_support::TempWorktree;

struct GitFixture {
    wt: TempWorktree,
}

impl GitFixture {
    fn new(name: &str) -> Self {
        let wt = TempWorktree::new(&format!("git-{name}"));
        let f = Self { wt };
        f.git(&["init", "-b", "main"]);
        f.git(&["config", "user.name", "Lens Test"]);
        f.git(&["config", "user.email", "lens-test@example.com"]);
        f.git(&["config", "commit.gpgsign", "false"]);
        f
    }

    fn root(&self) -> &Path {
        self.wt.path()
    }

    fn git(&self, args: &[&str]) -> String {
        let out = Command::new("git")
            .arg("-C")
            .arg(self.root())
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
        self.wt.write(rel, text.as_bytes())
    }

    fn commit_all(&self, msg: &str) {
        self.git(&["add", "-A"]);
        self.git(&["commit", "-m", msg]);
    }
}

#[tokio::test]
async fn file_path_argument_then_normalizes_to_parent_and_resolves_worktree() {
    let f = GitFixture::new("file-path");
    let doc = f.write("docs/spec.md", "# Spec\n");
    f.commit_all("initial");
    let snap = GitCliAdapter
        .inspect_worktree(f.root(), Some(&doc), None)
        .await
        .unwrap();
    assert_eq!(snap.worktree.as_path(), fs::canonicalize(f.root()).unwrap());
    assert_eq!(snap.base, "main");
    assert_eq!(snap.branch, BranchKey::named("refs/heads/main").unwrap());
}

#[tokio::test]
async fn missing_or_non_worktree_or_bare_or_unborn_repo_then_fails_loudly() {
    let base = TempWorktree::new("git-invalid");
    let (missing, plain, bare, unborn) = (
        base.path().join("m"),
        base.path().join("p"),
        base.path().join("b"),
        base.path().join("u"),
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
        matches!(GitCliAdapter.inspect_worktree(f.root(), None, Some("bad")).await, Err(GitError::UnresolvableBase(ref r)) if r == "bad")
    );
    assert_eq!(
        GitCliAdapter
            .inspect_worktree(f.root(), None, None)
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
            .inspect_worktree(f.root(), None, None)
            .await
            .unwrap()
            .base,
        "origin/develop"
    );
    f.git(&["update-ref", "refs/heads/custom-base", &head]);
    assert_eq!(
        GitCliAdapter
            .inspect_worktree(f.root(), None, Some("custom-base"))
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
        GitCliAdapter.inspect_worktree(f.root(), None, None).await,
        Err(GitError::NoDefaultBase)
    ));
}

#[tokio::test]
async fn clean_worktree_at_base_then_reports_empty_changed_files() {
    let f = GitFixture::new("clean-worktree");
    f.write("README.md", "# Clean\n");
    f.commit_all("initial");
    let snap = GitCliAdapter
        .inspect_worktree(f.root(), None, Some("main"))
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
            .inspect_worktree(f.root(), None, Some("main"))
            .await
            .unwrap()
            .branch,
        BranchKey::Detached
    );
    f.git(&["checkout", "-b", "HEAD@detached"]);
    assert_eq!(
        GitCliAdapter
            .inspect_worktree(f.root(), None, Some("main"))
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
    symlink("README.md", f.root().join("link.md")).unwrap();
    f.commit_all("initial");
    let base_sha = f.git(&["rev-parse", "HEAD"]).trim().to_owned();
    f.git(&["checkout", "-b", "feature"]);
    fs::remove_file(f.root().join("link.md")).unwrap();
    f.write(".github/workflows/ci.yml", "name: ci-updated\n");
    f.write(".hidden/secret.md", "hidden");
    f.write("docs/new.md", "# New\n");

    let snap = GitCliAdapter
        .inspect_worktree(f.root(), None, Some(&base_sha))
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
        .inspect_worktree(f.root(), None, Some(&base_sha))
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

#[test]
fn rename_with_non_utf8_old_path_then_skips_rename_and_parses_following_entry() {
    let mut payload = Vec::new();
    payload.extend_from_slice(b":100644 100644 1111111 2222222 R100\0");
    payload.extend_from_slice(&[0xff, 0xfe]);
    payload.extend_from_slice(b"\0new.md\0");
    payload.extend_from_slice(b":100644 100644 3333333 4444444 M\0after.md\0");

    let files = parse_raw_diff_z(&payload);

    assert_eq!(
        files,
        vec![ChangedFile {
            path: "after.md".into(),
            status: FileStatus::Modified,
        }]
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
            .inspect_worktree(f.root(), None, Some("main"))
            .await,
        Err(GitError::NoMergeBase { .. })
    ));
}

#[tokio::test]
async fn read_base_text_then_classifies_regular_absent_tree_symlink_oversized_binary_and_pathspecs()
{
    let f = GitFixture::new("read-base-text");
    f.write("regular.md", "# Base\nHello\n");
    f.write("dir_to_file/inside.txt", "nested\n");
    f.write(":(top)a.md", "# Top Literal\n");
    f.write(":!a.md", "# Bang Literal\n");
    symlink("regular.md", f.root().join("link.md")).unwrap();
    let wt_bin = f.root().join("binary.bin");
    fs::write(&wt_bin, [0x61u8, 0x00, 0x62]).unwrap();
    let wt_utf8_bad = f.root().join("invalid-utf8.txt");
    fs::write(&wt_utf8_bad, [0xffu8, 0xfe, 0xfd]).unwrap();
    f.write("big.md", &"x".repeat(256));
    let exec_path = f.write("script.sh", "#!/bin/sh\necho hi\n");
    fs::set_permissions(
        &exec_path,
        std::os::unix::fs::PermissionsExt::from_mode(0o755),
    )
    .unwrap();
    f.commit_all("initial");

    let base_sha = CommitSha::new(f.git(&["rev-parse", "HEAD"]).trim().to_owned()).unwrap();
    let root = WorktreeRoot::new(f.root().to_path_buf()).unwrap();

    assert_eq!(
        GitCliAdapter
            .read_base_text(&root, &base_sha, "regular.md", 1024)
            .await
            .unwrap(),
        BaseObject::Utf8Text("# Base\nHello\n".to_owned())
    );
    assert_eq!(
        GitCliAdapter
            .read_base_text(&root, &base_sha, "script.sh", 1024)
            .await
            .unwrap(),
        BaseObject::Utf8Text("#!/bin/sh\necho hi\n".to_owned())
    );
    assert_eq!(
        GitCliAdapter
            .read_base_text(&root, &base_sha, "missing.md", 1024)
            .await
            .unwrap(),
        BaseObject::Absent
    );
    assert_eq!(
        GitCliAdapter
            .read_base_text(&root, &base_sha, "dir_to_file", 1024)
            .await
            .unwrap(),
        BaseObject::Absent
    );
    assert_eq!(
        GitCliAdapter
            .read_base_text(&root, &base_sha, "link.md", 1024)
            .await
            .unwrap(),
        BaseObject::Unavailable(BaseUnavailableReason::NonRegular)
    );
    assert_eq!(
        GitCliAdapter
            .read_base_text(&root, &base_sha, "big.md", 128)
            .await
            .unwrap(),
        BaseObject::Unavailable(BaseUnavailableReason::Oversized)
    );
    assert_eq!(
        GitCliAdapter
            .read_base_text(&root, &base_sha, "binary.bin", 1024)
            .await
            .unwrap(),
        BaseObject::Unavailable(BaseUnavailableReason::Binary)
    );
    assert_eq!(
        GitCliAdapter
            .read_base_text(&root, &base_sha, "invalid-utf8.txt", 1024)
            .await
            .unwrap(),
        BaseObject::Unavailable(BaseUnavailableReason::Binary)
    );
    assert_eq!(
        GitCliAdapter
            .read_base_text(&root, &base_sha, ":(top)a.md", 1024)
            .await
            .unwrap(),
        BaseObject::Utf8Text("# Top Literal\n".to_owned())
    );
    assert_eq!(
        GitCliAdapter
            .read_base_text(&root, &base_sha, ":!a.md", 1024)
            .await
            .unwrap(),
        BaseObject::Utf8Text("# Bang Literal\n".to_owned())
    );
}
