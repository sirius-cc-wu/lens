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
    root: &WorktreeRoot,
    relative_path: &str,
    tracked_paths: &HashSet<String>,
    visible_untracked_paths: &HashSet<String>,
) -> ContainedFileResolution {
    let Some(segments) = validate_relative_path(relative_path) else {
        return ContainedFileResolution::NotFoundOrUnauthorized;
    };
    if !is_authorized_member(relative_path, tracked_paths, visible_untracked_paths) {
        return ContainedFileResolution::NotFoundOrUnauthorized;
    }
    let candidate = match walk_contained_regular_file_result(root, &segments) {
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
        .map(|p| p.starts_with(root.as_path()))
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
        fs,
        os::unix::{ffi::OsStrExt, fs::symlink},
        path::PathBuf,
    };

    use super::*;

    struct Fixture {
        dir: PathBuf,
        root: WorktreeRoot,
    }

    impl Fixture {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "lens-review-containment-{}-{name}",
                std::process::id()
            ));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            let root = WorktreeRoot::new(dir.clone()).unwrap();
            Self { dir, root }
        }

        fn write(&self, rel: &str, data: &[u8]) -> PathBuf {
            let path = self.dir.join(rel);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, data).unwrap();
            path
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }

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

    #[test]
    fn tracked_dotfile_then_allowed_while_untracked_hidden_and_git_file_rejected() {
        let f = Fixture::new("hidden-vs-tracked");
        f.write(".github/workflows/ci.yml", b"name: ci\n");
        f.write(".hidden/secret.md", b"secret");
        f.write(".git", b"gitdir: /elsewhere\n");
        f.write("docs/notes.md", b"visible");
        let tracked = HashSet::from([".github/workflows/ci.yml".into(), ".git".into()]);
        let visible_untracked = HashSet::from(["docs/notes.md".into()]);

        assert!(is_path_allowed(
            ".github/workflows/ci.yml",
            &tracked,
            &visible_untracked
        ));
        assert!(!is_path_allowed(
            ".hidden/secret.md",
            &tracked,
            &visible_untracked
        ));
        assert!(!is_path_allowed(".git", &tracked, &visible_untracked));
        assert!(is_path_allowed(
            "docs/notes.md",
            &tracked,
            &visible_untracked
        ));
        assert!(matches!(
            open_and_read_contained(
                &f.root,
                ".github/workflows/ci.yml",
                &tracked,
                &visible_untracked
            ),
            ContainedFileResolution::Text { .. }
        ));
        assert_eq!(
            open_and_read_contained(&f.root, ".hidden/secret.md", &tracked, &visible_untracked),
            ContainedFileResolution::NotFoundOrUnauthorized
        );
        assert_eq!(
            open_and_read_contained(&f.root, ".git", &tracked, &visible_untracked),
            ContainedFileResolution::NotFoundOrUnauthorized
        );
        assert!(matches!(
            open_and_read_contained(&f.root, "docs/notes.md", &tracked, &visible_untracked),
            ContainedFileResolution::Text { .. }
        ));
        assert!(!is_visible_untracked_regular_file(
            &f.root,
            ".hidden/secret.md"
        ));
        assert!(is_visible_untracked_regular_file(&f.root, "docs/notes.md"));
    }

    #[test]
    fn hidden_path_in_visible_untracked_set_then_rejected_by_containment() {
        let f = Fixture::new("unvalidated-visible-untracked");
        f.write(".hidden/secret.md", b"secret");
        let tracked = HashSet::new();
        let visible_untracked = HashSet::from([".hidden/secret.md".into()]);

        assert!(!is_path_allowed(
            ".hidden/secret.md",
            &tracked,
            &visible_untracked
        ));
        assert_eq!(
            open_and_read_contained(&f.root, ".hidden/secret.md", &tracked, &visible_untracked),
            ContainedFileResolution::NotFoundOrUnauthorized
        );
    }

    #[test]
    fn untracked_ignored_file_then_rejected_while_tracked_ignored_file_allowed() {
        let f = Fixture::new("gitignore-containment");
        f.write("ignored/untracked.log", b"secret");
        f.write("ignored/tracked.log", b"tracked");
        let tracked = HashSet::from(["ignored/tracked.log".into()]);
        let visible_untracked = HashSet::new();

        assert!(!is_path_allowed(
            "ignored/untracked.log",
            &tracked,
            &visible_untracked
        ));
        assert_eq!(
            open_and_read_contained(
                &f.root,
                "ignored/untracked.log",
                &tracked,
                &visible_untracked
            ),
            ContainedFileResolution::NotFoundOrUnauthorized
        );
        assert!(matches!(
            open_and_read_contained(&f.root, "ignored/tracked.log", &tracked, &visible_untracked),
            ContainedFileResolution::Text { .. }
        ));
    }

    #[test]
    fn missing_and_unreadable_authorized_files_then_distinguish_unreadable_existing() {
        use std::os::unix::fs::PermissionsExt;

        let f = Fixture::new("missing-or-unreadable");
        let secret = f.write("docs/unreadable.md", b"nope");
        fs::set_permissions(&secret, fs::Permissions::from_mode(0o000)).unwrap();
        let tracked = HashSet::from(["docs/missing.md".into(), "docs/unreadable.md".into()]);
        let visible_untracked = HashSet::new();

        assert_eq!(
            open_and_read_contained(&f.root, "docs/missing.md", &tracked, &visible_untracked),
            ContainedFileResolution::NotFoundOrUnauthorized
        );
        assert_eq!(
            open_and_read_contained(&f.root, "docs/unreadable.md", &tracked, &visible_untracked),
            ContainedFileResolution::UnreadableExisting
        );
        fs::set_permissions(&secret, fs::Permissions::from_mode(0o600)).unwrap();
    }

    #[test]
    fn file_at_size_limit_then_allowed_while_one_byte_over_reports_oversized() {
        let f = Fixture::new("exact-size-limit");
        f.write("exact.txt", &vec![b'a'; MAX_REVIEW_FILE_BYTES as usize]);
        f.write("over.txt", &vec![b'a'; MAX_REVIEW_FILE_BYTES as usize + 1]);
        let tracked = HashSet::new();
        let visible_untracked = HashSet::from(["exact.txt".into(), "over.txt".into()]);

        assert!(matches!(
            open_and_read_contained(&f.root, "exact.txt", &tracked, &visible_untracked),
            ContainedFileResolution::Text {
                byte_size: MAX_REVIEW_FILE_BYTES,
                ..
            }
        ));
        assert!(matches!(
            open_and_read_contained(&f.root, "over.txt", &tracked, &visible_untracked),
            ContainedFileResolution::Oversized {
                byte_size,
                max_allowed: MAX_REVIEW_FILE_BYTES,
                ..
            } if byte_size == MAX_REVIEW_FILE_BYTES + 1
        ));
    }

    #[test]
    fn symlink_directory_and_fifo_then_rejected_without_blocking() {
        let f = Fixture::new("special-files");
        let real = f.write("src/real.rs", b"fn main() {}\n");
        let link = f.dir.join("src/link.rs");
        symlink(&real, &link).unwrap();
        let fifo = f.dir.join("src/pipe");
        let fifo_c = CString::new(fifo.as_os_str().as_bytes()).unwrap();
        // SAFETY: fifo_c is a valid NUL-terminated path inside the test temp directory.
        assert_eq!(unsafe { libc::mkfifo(fifo_c.as_ptr(), 0o600) }, 0);
        let tracked = HashSet::new();
        let visible_untracked =
            HashSet::from(["src/link.rs".into(), "src".into(), "src/pipe".into()]);

        assert!(open_regular_file_nofollow(&link).is_none());
        assert!(open_regular_file_nofollow(&fifo).is_none());
        for rel in ["src/link.rs", "src", "src/pipe"] {
            assert_eq!(
                open_and_read_contained(&f.root, rel, &tracked, &visible_untracked),
                ContainedFileResolution::NotFoundOrUnauthorized
            );
        }
    }

    #[test]
    fn oversized_binary_then_reports_oversized_before_binary_check() {
        let f = Fixture::new("size-before-binary");
        f.write("big.bin", &vec![0u8; MAX_REVIEW_FILE_BYTES as usize + 64]);
        f.write("small.bin", &[0u8, 1, 2]);
        f.write("bad.txt", &[0xff, 0xfe]);
        let tracked = HashSet::new();
        let visible_untracked =
            HashSet::from(["big.bin".into(), "small.bin".into(), "bad.txt".into()]);

        assert!(matches!(
            open_and_read_contained(&f.root, "big.bin", &tracked, &visible_untracked),
            ContainedFileResolution::Oversized { byte_size, max_allowed: MAX_REVIEW_FILE_BYTES, .. }
            if byte_size == MAX_REVIEW_FILE_BYTES + 64
        ));
        assert!(matches!(
            open_and_read_contained(&f.root, "small.bin", &tracked, &visible_untracked),
            ContainedFileResolution::Binary { .. }
        ));
        assert!(matches!(
            open_and_read_contained(&f.root, "bad.txt", &tracked, &visible_untracked),
            ContainedFileResolution::Binary { .. }
        ));
    }
}
