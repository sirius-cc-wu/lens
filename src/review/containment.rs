use std::{
    collections::HashSet,
    fs::{self, File, OpenOptions},
    io::ErrorKind,
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};

use crate::source_link::{read_bounded_bytes_from_file, BoundedRead};

use super::types::WorktreeRoot;

pub(crate) const MAX_REVIEW_FILE_BYTES: u64 = 2_097_152;

#[derive(Clone, Copy, Debug)]
pub(crate) struct ContainedScope<'a> {
    pub(crate) worktree: &'a WorktreeRoot,
    pub(crate) tracked_paths: &'a HashSet<String>,
    pub(crate) visible_untracked_paths: &'a HashSet<String>,
}

impl ContainedScope<'_> {
    pub(crate) fn allows(self, relative_path: &str) -> bool {
        is_path_allowed(
            relative_path,
            self.tracked_paths,
            self.visible_untracked_paths,
        )
    }

    pub(crate) fn open_and_read(self, relative_path: &str) -> ContainedFileResolution {
        open_and_read_contained(self, relative_path)
    }
}

#[derive(Debug, Eq, PartialEq)]
pub(crate) enum ContainedFileResolution {
    Text {
        path: String,
        content: String,
        byte_size: u64,
        revision: String,
    },
    Oversized {
        path: String,
        byte_size: u64,
        max_allowed: u64,
        revision: String,
    },
    Binary {
        path: String,
        revision: String,
    },
    NotFoundOrUnauthorized,
    UnreadableExisting,
}

pub(crate) fn validate_relative_path(relative_path: &str) -> Option<Vec<&str>> {
    if relative_path.is_empty()
        || relative_path.starts_with('/')
        || relative_path.ends_with('/')
        || relative_path.contains('\0')
        || relative_path.contains('\\')
    {
        return None;
    }
    let segments: Vec<&str> = relative_path.split('/').collect();
    if let Some(first) = segments.first() {
        let bytes = first.as_bytes();
        if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
            return None;
        }
    }
    segments
        .iter()
        .all(|s| !s.is_empty() && *s != "." && *s != ".." && !s.eq_ignore_ascii_case(".git"))
        .then_some(segments)
}

pub(crate) fn has_hidden_segment(relative_path: &str) -> bool {
    relative_path.split('/').any(|s| s.starts_with('.'))
}

fn is_authorized_member(
    relative_path: &str,
    tracked_paths: &HashSet<String>,
    visible_untracked_paths: &HashSet<String>,
) -> bool {
    tracked_paths.contains(relative_path)
        || (visible_untracked_paths.contains(relative_path) && !has_hidden_segment(relative_path))
}

pub(crate) fn is_path_allowed(
    relative_path: &str,
    tracked_paths: &HashSet<String>,
    visible_untracked_paths: &HashSet<String>,
) -> bool {
    validate_relative_path(relative_path).is_some()
        && is_authorized_member(relative_path, tracked_paths, visible_untracked_paths)
}

enum ContainedWalkResult {
    RegularFile(PathBuf),
    NotFoundOrUnauthorized,
    UnreadableExisting,
}

fn walk_contained_regular_file_result(
    root: &WorktreeRoot,
    segments: &[&str],
) -> ContainedWalkResult {
    let mut candidate = root.as_path().to_path_buf();
    for (index, segment) in segments.iter().enumerate() {
        candidate.push(segment);
        match fs::symlink_metadata(&candidate) {
            Ok(metadata) => {
                if metadata.file_type().is_symlink() {
                    return ContainedWalkResult::NotFoundOrUnauthorized;
                }
                let is_last = index + 1 == segments.len();
                if (!is_last && !metadata.is_dir()) || (is_last && !metadata.file_type().is_file())
                {
                    return ContainedWalkResult::NotFoundOrUnauthorized;
                }
            }
            Err(err) if err.kind() == ErrorKind::PermissionDenied => {
                return ContainedWalkResult::UnreadableExisting;
            }
            Err(_) => {
                return ContainedWalkResult::NotFoundOrUnauthorized;
            }
        }
    }
    ContainedWalkResult::RegularFile(candidate)
}

fn walk_contained_regular_file(root: &WorktreeRoot, segments: &[&str]) -> Option<PathBuf> {
    match walk_contained_regular_file_result(root, segments) {
        ContainedWalkResult::RegularFile(path) => Some(path),
        ContainedWalkResult::NotFoundOrUnauthorized | ContainedWalkResult::UnreadableExisting => {
            None
        }
    }
}

pub(crate) fn is_visible_untracked_regular_file(root: &WorktreeRoot, relative_path: &str) -> bool {
    !has_hidden_segment(relative_path)
        && validate_relative_path(relative_path)
            .and_then(|segments| walk_contained_regular_file(root, &segments))
            .is_some()
}

pub(crate) fn open_and_read_contained(
    scope: ContainedScope<'_>,
    relative_path: &str,
) -> ContainedFileResolution {
    let Some(segments) = validate_relative_path(relative_path) else {
        return ContainedFileResolution::NotFoundOrUnauthorized;
    };
    if !is_authorized_member(
        relative_path,
        scope.tracked_paths,
        scope.visible_untracked_paths,
    ) {
        return ContainedFileResolution::NotFoundOrUnauthorized;
    }
    let candidate = match walk_contained_regular_file_result(scope.worktree, &segments) {
        ContainedWalkResult::RegularFile(path) => path,
        ContainedWalkResult::NotFoundOrUnauthorized => {
            return ContainedFileResolution::NotFoundOrUnauthorized;
        }
        ContainedWalkResult::UnreadableExisting => {
            return ContainedFileResolution::UnreadableExisting;
        }
    };
    let file = match open_regular_file_nofollow_result(&candidate) {
        Ok(file) => file,
        Err(resolution) => return resolution,
    };
    if !fs::canonicalize(&candidate)
        .map(|p| p.starts_with(scope.worktree.as_path()))
        .unwrap_or(false)
    {
        return ContainedFileResolution::NotFoundOrUnauthorized;
    }
    let path = relative_path.to_owned();
    match read_bounded_bytes_from_file(file, MAX_REVIEW_FILE_BYTES) {
        BoundedRead::Ok { bytes, revision } => {
            if bytes.contains(&0) {
                return ContainedFileResolution::Binary { path, revision };
            }
            match String::from_utf8(bytes) {
                Ok(content) => ContainedFileResolution::Text {
                    path,
                    byte_size: content.len() as u64,
                    content,
                    revision,
                },
                Err(_) => ContainedFileResolution::Binary { path, revision },
            }
        }
        BoundedRead::TooLarge {
            byte_size,
            revision,
        } => ContainedFileResolution::Oversized {
            path,
            byte_size,
            max_allowed: MAX_REVIEW_FILE_BYTES,
            revision,
        },
        BoundedRead::Unreadable => ContainedFileResolution::UnreadableExisting,
    }
}

fn open_regular_file_nofollow_result(path: &Path) -> Result<File, ContainedFileResolution> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .map_err(|err| {
            if err.kind() == ErrorKind::PermissionDenied {
                ContainedFileResolution::UnreadableExisting
            } else {
                ContainedFileResolution::NotFoundOrUnauthorized
            }
        })?;
    let metadata = file.metadata().map_err(|err| {
        if err.kind() == ErrorKind::PermissionDenied {
            ContainedFileResolution::UnreadableExisting
        } else {
            ContainedFileResolution::NotFoundOrUnauthorized
        }
    })?;
    if metadata.file_type().is_file() {
        Ok(file)
    } else {
        Err(ContainedFileResolution::NotFoundOrUnauthorized)
    }
}

pub(crate) fn open_regular_file_nofollow(path: &Path) -> Option<File> {
    open_regular_file_nofollow_result(path).ok()
}

#[cfg(test)]
mod tests {
    use std::{
        collections::HashSet,
        ffi::CString,
        os::unix::{ffi::OsStrExt, fs::symlink},
    };

    use super::*;
    use crate::review::test_support::TempWorktree;

    #[test]
    fn invalid_segments_and_case_insensitive_git_then_rejected() {
        for path in [
            "",
            "/a.md",
            "a/",
            "a//b",
            "./a",
            "../a",
            "a/../b",
            "a\\b",
            "a\0b",
            "C:/win",
            "C:rel",
            ".git",
            ".git/config",
            ".GIT/config",
            "d/.Git/HEAD",
        ] {
            assert_eq!(
                validate_relative_path(path),
                None,
                "expected reject for {path}"
            );
        }
        assert!(validate_relative_path("docs/report:section").is_some());
    }

    fn scope<'a>(
        root: &'a WorktreeRoot,
        tracked: &'a HashSet<String>,
        visible_untracked: &'a HashSet<String>,
    ) -> ContainedScope<'a> {
        ContainedScope {
            worktree: root,
            tracked_paths: tracked,
            visible_untracked_paths: visible_untracked,
        }
    }

    #[test]
    fn tracked_dotfile_then_allowed_while_untracked_hidden_and_git_file_rejected() {
        let f = TempWorktree::new("containment-hidden-vs-tracked");
        f.write(".github/workflows/ci.yml", b"name: ci\n");
        f.write(".hidden/secret.md", b"secret");
        f.write(".git", b"gitdir: /elsewhere\n");
        f.write("docs/notes.md", b"visible");
        let tracked = HashSet::from([".github/workflows/ci.yml".into(), ".git".into()]);
        let visible_untracked = HashSet::from(["docs/notes.md".into()]);
        let ctx = scope(f.root(), &tracked, &visible_untracked);

        assert!(ctx.allows(".github/workflows/ci.yml"));
        assert!(!ctx.allows(".hidden/secret.md"));
        assert!(!ctx.allows(".git"));
        assert!(ctx.allows("docs/notes.md"));
        assert!(matches!(
            ctx.open_and_read(".github/workflows/ci.yml"),
            ContainedFileResolution::Text { .. }
        ));
        assert_eq!(
            ctx.open_and_read(".hidden/secret.md"),
            ContainedFileResolution::NotFoundOrUnauthorized
        );
        assert_eq!(
            ctx.open_and_read(".git"),
            ContainedFileResolution::NotFoundOrUnauthorized
        );
        assert!(matches!(
            ctx.open_and_read("docs/notes.md"),
            ContainedFileResolution::Text { .. }
        ));
        assert!(!is_visible_untracked_regular_file(
            f.root(),
            ".hidden/secret.md"
        ));
        assert!(is_visible_untracked_regular_file(f.root(), "docs/notes.md"));
    }

    #[test]
    fn hidden_path_in_visible_untracked_set_then_rejected_by_containment() {
        let f = TempWorktree::new("containment-unvalidated-visible-untracked");
        f.write(".hidden/secret.md", b"secret");
        let tracked = HashSet::new();
        let visible_untracked = HashSet::from([".hidden/secret.md".into()]);
        let ctx = scope(f.root(), &tracked, &visible_untracked);

        assert!(!ctx.allows(".hidden/secret.md"));
        assert_eq!(
            ctx.open_and_read(".hidden/secret.md"),
            ContainedFileResolution::NotFoundOrUnauthorized
        );
    }

    #[test]
    fn untracked_ignored_file_then_rejected_while_tracked_ignored_file_allowed() {
        let f = TempWorktree::new("containment-gitignore");
        f.write("ignored/untracked.log", b"secret");
        f.write("ignored/tracked.log", b"tracked");
        let tracked = HashSet::from(["ignored/tracked.log".into()]);
        let visible_untracked = HashSet::new();
        let ctx = scope(f.root(), &tracked, &visible_untracked);

        assert!(!ctx.allows("ignored/untracked.log"));
        assert_eq!(
            ctx.open_and_read("ignored/untracked.log"),
            ContainedFileResolution::NotFoundOrUnauthorized
        );
        assert!(matches!(
            ctx.open_and_read("ignored/tracked.log"),
            ContainedFileResolution::Text { .. }
        ));
    }

    #[test]
    fn missing_and_unreadable_authorized_files_then_distinguish_unreadable_existing() {
        let f = TempWorktree::new("containment-missing-or-unreadable");
        f.write_mode("docs/unreadable.md", b"nope", 0o000);
        let tracked = HashSet::from(["docs/missing.md".into(), "docs/unreadable.md".into()]);
        let visible_untracked = HashSet::new();
        let ctx = scope(f.root(), &tracked, &visible_untracked);

        assert_eq!(
            ctx.open_and_read("docs/missing.md"),
            ContainedFileResolution::NotFoundOrUnauthorized
        );
        assert_eq!(
            ctx.open_and_read("docs/unreadable.md"),
            ContainedFileResolution::UnreadableExisting
        );
    }

    #[test]
    fn file_at_size_limit_then_allowed_while_one_byte_over_reports_oversized() {
        let f = TempWorktree::new("containment-exact-size-limit");
        f.write("exact.txt", &vec![b'a'; MAX_REVIEW_FILE_BYTES as usize]);
        f.write("over.txt", &vec![b'a'; MAX_REVIEW_FILE_BYTES as usize + 1]);
        let tracked = HashSet::new();
        let visible_untracked = HashSet::from(["exact.txt".into(), "over.txt".into()]);
        let ctx = scope(f.root(), &tracked, &visible_untracked);

        assert!(matches!(
            ctx.open_and_read("exact.txt"),
            ContainedFileResolution::Text {
                byte_size: MAX_REVIEW_FILE_BYTES,
                ..
            }
        ));
        assert!(matches!(
            ctx.open_and_read("over.txt"),
            ContainedFileResolution::Oversized {
                byte_size,
                max_allowed: MAX_REVIEW_FILE_BYTES,
                ..
            } if byte_size == MAX_REVIEW_FILE_BYTES + 1
        ));
    }

    #[test]
    fn symlink_directory_and_fifo_then_rejected_without_blocking() {
        let f = TempWorktree::new("containment-special-files");
        let real = f.write("src/real.rs", b"fn main() {}\n");
        let link = f.path().join("src/link.rs");
        symlink(&real, &link).unwrap();
        let fifo = f.path().join("src/pipe");
        let fifo_c = CString::new(fifo.as_os_str().as_bytes()).unwrap();
        // SAFETY: fifo_c is a valid NUL-terminated path inside the test temp directory.
        assert_eq!(unsafe { libc::mkfifo(fifo_c.as_ptr(), 0o600) }, 0);
        let tracked = HashSet::new();
        let visible_untracked =
            HashSet::from(["src/link.rs".into(), "src".into(), "src/pipe".into()]);
        let ctx = scope(f.root(), &tracked, &visible_untracked);

        assert!(open_regular_file_nofollow(&link).is_none());
        assert!(open_regular_file_nofollow(&fifo).is_none());
        for rel in ["src/link.rs", "src", "src/pipe"] {
            assert_eq!(
                ctx.open_and_read(rel),
                ContainedFileResolution::NotFoundOrUnauthorized
            );
        }
    }

    #[test]
    fn oversized_binary_then_reports_oversized_before_binary_check() {
        let f = TempWorktree::new("containment-size-before-binary");
        f.write("big.bin", &vec![0u8; MAX_REVIEW_FILE_BYTES as usize + 64]);
        f.write("small.bin", &[0u8, 1, 2]);
        f.write("bad.txt", &[0xff, 0xfe]);
        let tracked = HashSet::new();
        let visible_untracked =
            HashSet::from(["big.bin".into(), "small.bin".into(), "bad.txt".into()]);
        let ctx = scope(f.root(), &tracked, &visible_untracked);

        assert!(matches!(
            ctx.open_and_read("big.bin"),
            ContainedFileResolution::Oversized { byte_size, max_allowed: MAX_REVIEW_FILE_BYTES, .. }
            if byte_size == MAX_REVIEW_FILE_BYTES + 64
        ));
        assert!(matches!(
            ctx.open_and_read("small.bin"),
            ContainedFileResolution::Binary { .. }
        ));
        assert!(matches!(
            ctx.open_and_read("bad.txt"),
            ContainedFileResolution::Binary { .. }
        ));
    }
}
