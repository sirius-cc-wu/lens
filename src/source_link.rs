use std::{
    fs::{self, File, OpenOptions},
    io::Read,
    path::{Component, Path, PathBuf},
    time::UNIX_EPOCH,
};

use percent_encoding::{percent_decode_str, utf8_percent_encode, AsciiSet, CONTROLS};

#[allow(dead_code)] // Scaffolding: consumed in Slice 3
pub(crate) const MAX_SOURCE_SIZE: u64 = 2 * 1024 * 1024;

#[allow(dead_code)] // Scaffolding: consumed in Slice 2
const ROUTE_SEGMENT_ENCODE_SET: &AsciiSet = &CONTROLS
    .add(b' ')
    .add(b'"')
    .add(b'#')
    .add(b'%')
    .add(b'&')
    .add(b'\'')
    .add(b':')
    .add(b'<')
    .add(b'>')
    .add(b'?');

#[allow(dead_code)] // Scaffolding: consumed in Slice 3
#[derive(Debug, Eq, PartialEq)]
pub(crate) struct AuthorizedSourceFile {
    pub(crate) relative_identifier: String,
    pub(crate) canonical_path: PathBuf,
    pub(crate) content: String,
    pub(crate) line_count: usize,
    pub(crate) byte_size: u64,
    pub(crate) revision: String,
}

#[allow(dead_code)] // Scaffolding: consumed in Slice 3
#[derive(Debug, Eq, PartialEq)]
pub(crate) enum SourceResolution {
    Authorized(AuthorizedSourceFile),
    TooLarge {
        relative_identifier: String,
        byte_size: u64,
        max_allowed: u64,
        revision: String,
    },
    Binary {
        relative_identifier: String,
        revision: String,
    },
    NotFoundOrUnauthorized,
}

const VSCODE_PATH_ENCODE_SET: &AsciiSet = &CONTROLS
    .add(b' ')
    .add(b'!')
    .add(b'"')
    .add(b'#')
    .add(b'$')
    .add(b'%')
    .add(b'&')
    .add(b'\'')
    .add(b'(')
    .add(b')')
    .add(b'*')
    .add(b'+')
    .add(b',')
    .add(b';')
    .add(b'<')
    .add(b'=')
    .add(b'>')
    .add(b'?')
    .add(b'@')
    .add(b'[')
    .add(b'\\')
    .add(b']')
    .add(b'^')
    .add(b'`')
    .add(b'{')
    .add(b'|')
    .add(b'}');

pub(crate) struct SourceLinkResolver {
    document_root: PathBuf,
}

impl SourceLinkResolver {
    pub(crate) fn new(document_root: PathBuf) -> Self {
        debug_assert!(document_root.is_absolute());
        Self { document_root }
    }

    pub(crate) fn resolve(&self, current_document: &Path, destination: &str) -> Option<String> {
        let (_, canonical_target) = self.resolve_relative_path(current_document, destination)?;
        vscode_url(&canonical_target)
    }

    pub(crate) fn resolve_relative_path(
        &self,
        current_document: &Path,
        destination: &str,
    ) -> Option<(String, PathBuf)> {
        let current_document = identifier_relative_to(&self.document_root, current_document)?;
        let target_identifier = normalize_relative_link(&current_document, destination)?;
        self.resolve_validated_segments(&target_identifier)
    }

    pub(crate) fn resolve_authorized_path(&self, relative_path: &str) -> Option<(String, PathBuf)> {
        self.resolve_validated_segments(relative_path)
    }

    #[allow(dead_code)] // Scaffolding: consumed in Slice 3
    pub(crate) fn resolve_source_content(&self, relative_path: &str) -> SourceResolution {
        let Some((relative_identifier, canonical_path)) =
            self.resolve_authorized_path(relative_path)
        else {
            return SourceResolution::NotFoundOrUnauthorized;
        };
        if crate::target::document_kind(&canonical_path).is_some() {
            return SourceResolution::NotFoundOrUnauthorized;
        }
        match read_bounded_bytes(&canonical_path, MAX_SOURCE_SIZE) {
            BoundedRead::Ok { bytes, revision } => {
                if bytes.contains(&0) {
                    return SourceResolution::Binary {
                        relative_identifier,
                        revision,
                    };
                }
                let Ok(content) = String::from_utf8(bytes) else {
                    return SourceResolution::Binary {
                        relative_identifier,
                        revision,
                    };
                };
                let line_count = content.lines().count();
                let byte_size = content.len() as u64;
                SourceResolution::Authorized(AuthorizedSourceFile {
                    relative_identifier,
                    canonical_path,
                    content,
                    line_count,
                    byte_size,
                    revision,
                })
            }
            BoundedRead::TooLarge {
                byte_size,
                revision,
            } => SourceResolution::TooLarge {
                relative_identifier,
                byte_size,
                max_allowed: MAX_SOURCE_SIZE,
                revision,
            },
            BoundedRead::Unreadable => SourceResolution::NotFoundOrUnauthorized,
        }
    }

    #[allow(dead_code)] // Scaffolding: consumed in Slice 3
    pub(crate) fn source_revision(&self, relative_path: &str) -> Option<String> {
        let (_, canonical_path) = self.resolve_authorized_path(relative_path)?;
        if crate::target::document_kind(&canonical_path).is_some() {
            return None;
        }
        let file = open_regular_file(&canonical_path)?;
        let metadata = file.metadata().ok()?;
        Some(revision_from_metadata(&metadata))
    }

    fn resolve_validated_segments(&self, relative_path: &str) -> Option<(String, PathBuf)> {
        if relative_path.is_empty()
            || relative_path.starts_with('/')
            || relative_path.ends_with('/')
            || relative_path.contains('\\')
            || relative_path.contains('\0')
            || Path::new(relative_path).is_absolute()
            || !Path::new(relative_path)
                .components()
                .all(|component| matches!(component, Component::Normal(_)))
        {
            return None;
        }

        let mut candidate = self.document_root.clone();
        let segments = relative_path.split('/').collect::<Vec<_>>();
        for (index, segment) in segments.iter().enumerate() {
            if segment.is_empty() || *segment == "." || *segment == ".." || segment.starts_with('.')
            {
                return None;
            }
            candidate.push(segment);
            let metadata = fs::symlink_metadata(&candidate).ok()?;
            if metadata.file_type().is_symlink() {
                return None;
            }
            let is_target = index + 1 == segments.len();
            if (!is_target && !metadata.is_dir()) || (is_target && !metadata.file_type().is_file())
            {
                return None;
            }
        }

        let file = open_regular_file(&candidate)?;
        drop(file);
        let canonical_target = fs::canonicalize(candidate).ok()?;
        if !canonical_target.starts_with(&self.document_root) {
            return None;
        }
        let relative_identifier = identifier_relative_to(&self.document_root, &canonical_target)?;
        Some((relative_identifier, canonical_target))
    }
}

#[allow(dead_code)] // Scaffolding: consumed in Slice 2
pub(crate) fn encode_route_path(relative_path: &str) -> String {
    relative_path
        .split('/')
        .map(|segment| utf8_percent_encode(segment, ROUTE_SEGMENT_ENCODE_SET).to_string())
        .collect::<Vec<_>>()
        .join("/")
}

#[allow(dead_code)] // Scaffolding: consumed in Slice 3
enum BoundedRead {
    Ok { bytes: Vec<u8>, revision: String },
    TooLarge { byte_size: u64, revision: String },
    Unreadable,
}

#[allow(dead_code)] // Scaffolding: consumed in Slice 3
fn read_bounded_bytes(path: &Path, max_bytes: u64) -> BoundedRead {
    let Some(file) = open_regular_file(path) else {
        return BoundedRead::Unreadable;
    };
    let Ok(metadata) = file.metadata() else {
        return BoundedRead::Unreadable;
    };
    let revision = revision_from_metadata(&metadata);
    let meta_len = metadata.len();
    if meta_len > max_bytes {
        return BoundedRead::TooLarge {
            byte_size: meta_len,
            revision,
        };
    }
    let mut bytes = Vec::with_capacity(meta_len.min(max_bytes) as usize);
    if file.take(max_bytes + 1).read_to_end(&mut bytes).is_err() {
        return BoundedRead::Unreadable;
    }
    if bytes.len() as u64 > max_bytes {
        return BoundedRead::TooLarge {
            byte_size: meta_len.max(bytes.len() as u64),
            revision,
        };
    }
    BoundedRead::Ok { bytes, revision }
}

#[allow(dead_code)] // Scaffolding: consumed in Slice 3
pub(crate) fn read_bounded_utf8_file(path: &Path, max_bytes: u64) -> Option<String> {
    let BoundedRead::Ok { bytes, .. } = read_bounded_bytes(path, max_bytes) else {
        return None;
    };
    if bytes.contains(&0) {
        return None;
    }
    String::from_utf8(bytes).ok()
}

fn open_regular_file(path: &Path) -> Option<File> {
    let pre_open_metadata = fs::symlink_metadata(path).ok()?;
    if !pre_open_metadata.file_type().is_file() {
        return None;
    }
    let file = open_nonblocking_nofollow(path).ok()?;
    let opened_metadata = file.metadata().ok()?;
    opened_metadata.file_type().is_file().then_some(file)
}

#[cfg(unix)]
fn open_nonblocking_nofollow(path: &Path) -> std::io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt;

    OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
}

#[cfg(not(unix))]
fn open_nonblocking_nofollow(path: &Path) -> std::io::Result<File> {
    OpenOptions::new().read(true).open(path)
}

#[allow(dead_code)] // Scaffolding: consumed in Slice 3
fn revision_from_metadata(metadata: &fs::Metadata) -> String {
    let duration = metadata
        .modified()
        .ok()
        .and_then(|modified| modified.duration_since(UNIX_EPOCH).ok())
        .unwrap_or_default();
    format!(
        "{}:{}:{}",
        duration.as_secs(),
        duration.subsec_nanos(),
        metadata.len()
    )
}

pub(crate) fn normalize_relative_link(current_document: &str, destination: &str) -> Option<String> {
    if !has_valid_percent_encoding(destination) {
        return None;
    }
    let decoded = percent_decode_str(destination).decode_utf8().ok()?;
    if decoded.is_empty()
        || decoded.starts_with('/')
        || decoded.contains('\\')
        || has_uri_scheme(&decoded)
    {
        return None;
    }

    let mut components = current_document.split('/').collect::<Vec<_>>();
    components.pop();

    for component in decoded.split('/') {
        match component {
            "" | "." => {}
            ".." => {
                components.pop()?;
            }
            component => components.push(component),
        }
    }

    (!components.is_empty()).then(|| components.join("/"))
}

fn has_valid_percent_encoding(destination: &str) -> bool {
    let bytes = destination.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            if index + 2 >= bytes.len()
                || !bytes[index + 1].is_ascii_hexdigit()
                || !bytes[index + 2].is_ascii_hexdigit()
            {
                return false;
            }
            index += 3;
        } else {
            index += 1;
        }
    }
    true
}

fn identifier_relative_to(root: &Path, path: &Path) -> Option<String> {
    path.strip_prefix(root)
        .ok()?
        .to_str()
        .map(|identifier| identifier.replace(std::path::MAIN_SEPARATOR, "/"))
}

fn has_uri_scheme(destination: &str) -> bool {
    let Some((scheme, _)) = destination.split_once(':') else {
        return false;
    };
    !scheme.is_empty()
        && scheme.chars().enumerate().all(|(index, character)| {
            if index == 0 {
                character.is_ascii_alphabetic()
            } else {
                character.is_ascii_alphanumeric() || matches!(character, '+' | '-' | '.')
            }
        })
}

fn vscode_url(path: &Path) -> Option<String> {
    let mut normalized = path.to_str()?.replace('\\', "/");
    if let Some(verbatim) = normalized.strip_prefix("//?/") {
        normalized = verbatim
            .strip_prefix("UNC/")
            .map_or_else(|| verbatim.to_owned(), |unc| format!("//{unc}"));
    }
    let normalized = normalized.strip_prefix('/').unwrap_or(&normalized);
    if has_ambiguous_vscode_position_suffix(normalized) {
        return None;
    }
    Some(format!(
        "vscode://file/{}",
        utf8_percent_encode(normalized, VSCODE_PATH_ENCODE_SET)
    ))
}

fn has_ambiguous_vscode_position_suffix(path: &str) -> bool {
    path.rsplit_once(':').is_some_and(|(_, suffix)| {
        !suffix.is_empty() && suffix.bytes().all(|byte| byte.is_ascii_digit())
    })
}

#[cfg(test)]
mod tests {
    use std::{
        fs,
        path::{Path, PathBuf},
    };

    use super::{
        encode_route_path, normalize_relative_link, read_bounded_utf8_file, vscode_url,
        AuthorizedSourceFile, SourceLinkResolver, SourceResolution, MAX_SOURCE_SIZE,
    };

    struct Fixture {
        root: PathBuf,
        outside_file: PathBuf,
    }

    impl Fixture {
        fn new(name: &str) -> Self {
            let root = std::env::temp_dir()
                .join(format!("lens-source-link-{}-{name}", std::process::id()));
            let outside_file = root.with_extension("outside.rs");
            fs::create_dir_all(root.join("docs")).expect("source-link fixture should create docs");
            fs::create_dir_all(root.join("src"))
                .expect("source-link fixture should create source directory");
            fs::write(root.join("docs/design.md"), "# Design")
                .expect("source-link fixture should create its document");
            fs::write(&outside_file, "outside")
                .expect("source-link fixture should create its outside file");
            Self { root, outside_file }
        }

        fn write(&self, relative: &str) -> PathBuf {
            let path = self.root.join(relative);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).expect("source-link fixture should create file parent");
            }
            fs::write(&path, "source").expect("source-link fixture file should be writable");
            path
        }

        fn resolver(&self) -> SourceLinkResolver {
            SourceLinkResolver::new(
                fs::canonicalize(&self.root).expect("fixture root should canonicalize"),
            )
        }

        fn document(&self) -> PathBuf {
            fs::canonicalize(self.root.join("docs/design.md"))
                .expect("fixture document should canonicalize")
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
            let _ = fs::remove_file(&self.outside_file);
        }
    }

    #[test]
    fn source_link_inside_root_then_emits_vscode_file_url() {
        // Arrange
        let fixture = Fixture::new("inside-root");
        fixture.write("src/lib.rs");
        let resolver = fixture.resolver();
        #[cfg(not(windows))]
        let canonical_source =
            fs::canonicalize(fixture.root.join("src/lib.rs")).expect("source should canonicalize");

        // Act
        let resolved = resolver.resolve(&fixture.document(), "../src/lib.rs");

        // Assert
        let resolved = resolved.expect("qualifying source should resolve");
        assert!(resolved.starts_with("vscode://file/"));
        assert!(resolved.ends_with("/src/lib.rs"));
        #[cfg(not(windows))]
        assert_eq!(
            resolved,
            format!("vscode://file{}", canonical_source.display())
        );
    }

    #[test]
    fn source_link_with_spaces_then_percent_encodes_canonical_path() {
        // Arrange
        let fixture = Fixture::new("encoded-path");
        fixture.write("src/source file-測試.rs");
        let resolver = fixture.resolver();

        // Act
        let resolved = resolver
            .resolve(
                &fixture.document(),
                "../src/source%20file-%E6%B8%AC%E8%A9%A6.rs",
            )
            .expect("qualifying source should resolve");

        // Assert
        assert!(resolved.ends_with("/src/source%20file-%E6%B8%AC%E8%A9%A6.rs"));
    }

    #[cfg(unix)]
    #[test]
    fn source_file_with_numeric_colon_suffix_then_omits_vscode_url() {
        // Arrange
        let fixture = Fixture::new("numeric-colon-suffix");
        fixture.write("src/report:33");
        fixture.write("src/report:33:4");
        fixture.write("src/report:section");
        let resolver = fixture.resolver();

        // Act
        let line_ambiguous = resolver.resolve(&fixture.document(), "../src/report:33");
        let column_ambiguous = resolver.resolve(&fixture.document(), "../src/report:33:4");
        let unambiguous = resolver.resolve(&fixture.document(), "../src/report:section");

        // Assert
        assert!(line_ambiguous.is_none());
        assert!(column_ambiguous.is_none());
        assert!(unambiguous.is_some());
    }

    #[test]
    fn source_link_outside_root_then_omits_vscode_url() {
        // Arrange
        let fixture = Fixture::new("outside-root");
        fixture.write("src/inside.rs");
        let resolver = fixture.resolver();
        let outside_name = fixture
            .outside_file
            .file_name()
            .expect("outside file should have a name")
            .to_string_lossy();

        // Act
        let inside = resolver.resolve(&fixture.document(), "../src/inside.rs");
        let outside = resolver.resolve(&fixture.document(), &format!("../../{}", outside_name));

        // Assert
        assert!(inside.is_some());
        assert!(outside.is_none());
    }

    #[cfg(unix)]
    #[test]
    fn source_link_through_symlink_then_omits_vscode_url() {
        use std::os::unix::fs::symlink;

        // Arrange
        let fixture = Fixture::new("symlink");
        let source = fixture.write("src/real.rs");
        let file_link = fixture.root.join("src/linked.rs");
        let directory_link = fixture.root.join("linked-src");
        symlink(source, file_link).expect("source-link fixture should create file symlink");
        symlink(fixture.root.join("src"), directory_link)
            .expect("source-link fixture should create directory symlink");
        let resolver = fixture.resolver();

        // Act
        let direct = resolver.resolve(&fixture.document(), "../src/real.rs");
        let linked_file = resolver.resolve(&fixture.document(), "../src/linked.rs");
        let linked_directory = resolver.resolve(&fixture.document(), "../linked-src/real.rs");

        // Assert
        assert!(direct.is_some());
        assert!(linked_file.is_none());
        assert!(linked_directory.is_none());
    }

    #[test]
    fn source_link_beneath_hidden_directory_then_omits_vscode_url() {
        // Arrange
        let fixture = Fixture::new("hidden");
        fixture.write("src/visible.rs");
        fixture.write(".hidden/source.rs");
        fixture.write("src/.hidden.rs");
        let resolver = fixture.resolver();

        // Act
        let visible = resolver.resolve(&fixture.document(), "../src/visible.rs");
        let hidden_directory = resolver.resolve(&fixture.document(), "../.hidden/source.rs");
        let hidden_file = resolver.resolve(&fixture.document(), "../src/.hidden.rs");

        // Assert
        assert!(visible.is_some());
        assert!(hidden_directory.is_none());
        assert!(hidden_file.is_none());
    }

    #[test]
    fn missing_or_directory_source_link_then_omits_vscode_url() {
        // Arrange
        let fixture = Fixture::new("non-file");
        fixture.write("src/visible.rs");
        let resolver = fixture.resolver();

        // Act
        let visible = resolver.resolve(&fixture.document(), "../src/visible.rs");
        let missing = resolver.resolve(&fixture.document(), "../src/missing.rs");
        let directory = resolver.resolve(&fixture.document(), "../src");

        // Assert
        assert!(visible.is_some());
        assert!(missing.is_none());
        assert!(directory.is_none());
    }

    #[test]
    fn absolute_source_link_then_omits_vscode_url() {
        // Arrange
        let fixture = Fixture::new("absolute");
        fixture.write("src/visible.rs");
        let resolver = fixture.resolver();

        // Act
        let visible = resolver.resolve(&fixture.document(), "../src/visible.rs");
        let absolute = resolver.resolve(&fixture.document(), "/etc/hosts");
        let windows_absolute = resolver.resolve(&fixture.document(), r"C:\source\main.rs");

        // Assert
        assert!(visible.is_some());
        assert!(absolute.is_none());
        assert!(windows_absolute.is_none());
    }

    #[test]
    fn encoded_relative_link_then_normalizes_without_suffix() {
        // Arrange
        let current_document = "docs/design.md";

        // Act
        let normalized = normalize_relative_link(
            current_document,
            "../src/source%20file-%E6%B8%AC%E8%A9%A6.rs",
        );

        // Assert
        assert_eq!(normalized.as_deref(), Some("src/source file-測試.rs"));
    }

    #[test]
    fn invalidly_encoded_source_link_then_omits_vscode_url() {
        // Arrange
        let fixture = Fixture::new("invalid-encoding");
        fixture.write("src/visible.rs");
        fixture.write("src/bad%ZZ.rs");
        let resolver = fixture.resolver();

        // Act
        let visible = resolver.resolve(&fixture.document(), "../src/visible.rs");
        let invalid = resolver.resolve(&fixture.document(), "../src/bad%ZZ.rs");

        // Assert
        assert!(visible.is_some());
        assert!(invalid.is_none());
    }

    #[test]
    fn windows_path_then_uses_forward_separators_and_preserves_drive_letter() {
        // Arrange
        let path = Path::new(r"C:\Users\Ada Lovelace\專案\main.rs");

        // Act
        let url = vscode_url(path);

        // Assert
        assert_eq!(
            url.as_deref(),
            Some("vscode://file/C:/Users/Ada%20Lovelace/%E5%B0%88%E6%A1%88/main.rs")
        );
    }

    #[test]
    fn valid_repository_source_file_then_resolves_content_and_metadata() {
        // Arrange
        let fixture = Fixture::new("valid-source-content");
        let path = fixture.root.join("src/main.rs");
        fs::write(&path, "fn main() {}\nprintln!(\"hi\");\n")
            .expect("source fixture should be writable");
        let resolver = fixture.resolver();

        // Act
        let resolution = resolver.resolve_source_content("src/main.rs");
        let revision = resolver.source_revision("src/main.rs");

        // Assert
        let SourceResolution::Authorized(AuthorizedSourceFile {
            relative_identifier,
            canonical_path,
            content,
            line_count,
            byte_size,
            revision: resolved_revision,
        }) = resolution
        else {
            panic!("expected authorized source file");
        };
        assert_eq!(relative_identifier, "src/main.rs");
        assert_eq!(
            canonical_path,
            fs::canonicalize(&path).expect("source should canonicalize")
        );
        assert_eq!(content, "fn main() {}\nprintln!(\"hi\");\n");
        assert_eq!(line_count, 2);
        assert_eq!(byte_size, 29);
        assert_eq!(Some(resolved_revision), revision);
    }

    #[cfg(unix)]
    #[test]
    fn posix_colon_filename_then_resolves_authorized_path() {
        // Arrange
        let fixture = Fixture::new("posix-colon");
        fixture.write("report:section");
        fixture.write("src/report:section");
        let resolver = fixture.resolver();

        // Act
        let direct = resolver.resolve_authorized_path("report:section");
        let relative = resolver.resolve_relative_path(&fixture.document(), "../report:section");
        let nested = resolver.resolve_relative_path(&fixture.document(), "../src/report:section");

        // Assert
        assert_eq!(
            direct.as_ref().map(|(id, _)| id.as_str()),
            Some("report:section")
        );
        assert_eq!(
            relative.as_ref().map(|(id, _)| id.as_str()),
            Some("report:section")
        );
        assert_eq!(
            nested.as_ref().map(|(id, _)| id.as_str()),
            Some("src/report:section")
        );
    }

    #[test]
    fn target_outside_document_root_then_returns_not_found() {
        // Arrange
        let fixture = Fixture::new("authorized-outside");
        let resolver = fixture.resolver();
        let outside_name = fixture
            .outside_file
            .file_name()
            .expect("outside file should have a name")
            .to_string_lossy();

        // Act
        let traversal = resolver.resolve_source_content(&format!("../{outside_name}"));
        let leading_slash = resolver.resolve_source_content("/src/main.rs");
        let double_slash = resolver.resolve_source_content("src//main.rs");
        let trailing_slash = resolver.resolve_source_content("src/");
        let backslash = resolver.resolve_source_content("src\\main.rs");
        let nul_byte = resolver.resolve_source_content("src/main.rs\0");

        // Assert
        assert_eq!(traversal, SourceResolution::NotFoundOrUnauthorized);
        assert_eq!(leading_slash, SourceResolution::NotFoundOrUnauthorized);
        assert_eq!(double_slash, SourceResolution::NotFoundOrUnauthorized);
        assert_eq!(trailing_slash, SourceResolution::NotFoundOrUnauthorized);
        assert_eq!(backslash, SourceResolution::NotFoundOrUnauthorized);
        assert_eq!(nul_byte, SourceResolution::NotFoundOrUnauthorized);
    }

    #[test]
    fn hidden_target_path_then_returns_not_found() {
        // Arrange
        let fixture = Fixture::new("authorized-hidden");
        let hidden = fixture.root.join(".env");
        fs::write(&hidden, vec![0u8; (MAX_SOURCE_SIZE as usize) + 10])
            .expect("hidden file should be writable");
        let resolver = fixture.resolver();

        // Act
        let resolution = resolver.resolve_source_content(".env");
        let revision = resolver.source_revision(".env");

        // Assert
        assert_eq!(resolution, SourceResolution::NotFoundOrUnauthorized);
        assert_eq!(revision, None);
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_file_target_then_returns_not_found() {
        use std::os::unix::fs::symlink;

        // Arrange
        let fixture = Fixture::new("authorized-symlink");
        let source = fixture.write("src/real.rs");
        symlink(source, fixture.root.join("src/linked.rs"))
            .expect("symlink fixture should be creatable");
        let resolver = fixture.resolver();

        // Act
        let resolution = resolver.resolve_source_content("src/linked.rs");
        let revision = resolver.source_revision("src/linked.rs");

        // Assert
        assert_eq!(resolution, SourceResolution::NotFoundOrUnauthorized);
        assert_eq!(revision, None);
    }

    #[test]
    fn markdown_or_plantuml_target_then_returns_not_found_for_source_content() {
        // Arrange
        let fixture = Fixture::new("doc-exclusion");
        fixture.write("README.md");
        fixture.write("docs/guide.markdown");
        fixture.write("diagrams/arch.puml");
        let resolver = fixture.resolver();

        // Act
        let md = resolver.resolve_source_content("README.md");
        let markdown = resolver.resolve_source_content("docs/guide.markdown");
        let puml = resolver.resolve_source_content("diagrams/arch.puml");
        let md_rev = resolver.source_revision("README.md");

        // Assert
        assert_eq!(md, SourceResolution::NotFoundOrUnauthorized);
        assert_eq!(markdown, SourceResolution::NotFoundOrUnauthorized);
        assert_eq!(puml, SourceResolution::NotFoundOrUnauthorized);
        assert_eq!(md_rev, None);
    }

    #[test]
    fn file_at_size_limit_then_resolves_and_over_limit_returns_too_large() {
        // Arrange
        let fixture = Fixture::new("size-limit");
        let at_limit = fixture.root.join("src/exact.txt");
        let over_limit = fixture.root.join("src/over.txt");
        fs::write(&at_limit, vec![b'a'; MAX_SOURCE_SIZE as usize])
            .expect("at-limit file should be writable");
        fs::write(&over_limit, vec![b'a'; (MAX_SOURCE_SIZE as usize) + 1])
            .expect("over-limit file should be writable");
        let resolver = fixture.resolver();

        // Act
        let exact_res = resolver.resolve_source_content("src/exact.txt");
        let over_res = resolver.resolve_source_content("src/over.txt");
        let bounded_exact = read_bounded_utf8_file(&at_limit, MAX_SOURCE_SIZE);
        let bounded_over = read_bounded_utf8_file(&over_limit, MAX_SOURCE_SIZE);

        // Assert
        assert!(matches!(exact_res, SourceResolution::Authorized(_)));
        assert!(matches!(
            over_res,
            SourceResolution::TooLarge {
                byte_size,
                max_allowed,
                ..
            } if byte_size == MAX_SOURCE_SIZE + 1 && max_allowed == MAX_SOURCE_SIZE
        ));
        assert!(bounded_exact.is_some());
        assert!(bounded_over.is_none());
    }

    #[test]
    fn oversized_binary_file_then_returns_too_large_before_binary_check() {
        // Arrange
        let fixture = Fixture::new("oversized-binary");
        let path = fixture.root.join("src/huge.bin");
        fs::write(&path, vec![0u8; (MAX_SOURCE_SIZE as usize) + 100])
            .expect("oversized binary file should be writable");
        let resolver = fixture.resolver();

        // Act
        let resolution = resolver.resolve_source_content("src/huge.bin");

        // Assert
        assert!(matches!(
            resolution,
            SourceResolution::TooLarge {
                relative_identifier,
                byte_size,
                max_allowed,
                revision,
            } if relative_identifier == "src/huge.bin"
                && byte_size == MAX_SOURCE_SIZE + 100
                && max_allowed == MAX_SOURCE_SIZE
                && !revision.is_empty()
        ));
    }

    #[test]
    fn binary_file_with_null_bytes_and_invalid_utf8_then_returns_binary() {
        // Arrange
        let fixture = Fixture::new("binary-files");
        fs::write(fixture.root.join("src/nul.bin"), b"hello\0world")
            .expect("nul file should be writable");
        fs::write(fixture.root.join("src/bad_utf8.bin"), [0xff, 0xfe, 0xfd])
            .expect("invalid utf8 file should be writable");
        let resolver = fixture.resolver();

        // Act
        let nul_res = resolver.resolve_source_content("src/nul.bin");
        let utf8_res = resolver.resolve_source_content("src/bad_utf8.bin");
        let bounded_nul =
            read_bounded_utf8_file(&fixture.root.join("src/nul.bin"), MAX_SOURCE_SIZE);

        // Assert
        assert!(matches!(
            nul_res,
            SourceResolution::Binary {
                relative_identifier,
                revision,
            } if relative_identifier == "src/nul.bin" && !revision.is_empty()
        ));
        assert!(matches!(
            utf8_res,
            SourceResolution::Binary {
                relative_identifier,
                revision,
            } if relative_identifier == "src/bad_utf8.bin" && !revision.is_empty()
        ));
        assert!(bounded_nul.is_none());
    }

    #[test]
    fn special_character_path_then_encodes_route_segments() {
        // Arrange
        let paths = [
            "src/example file.rs",
            "report:section",
            "docs/a%b#c?d&e'f\"g<h>i.txt",
            "src/source file-測試.rs",
        ];

        // Act
        let encoded = paths.map(encode_route_path);

        // Assert
        assert_eq!(
            encoded,
            [
                "src/example%20file.rs",
                "report%3Asection",
                "docs/a%25b%23c%3Fd%26e%27f%22g%3Ch%3Ei.txt",
                "src/source%20file-%E6%B8%AC%E8%A9%A6.rs",
            ]
        );
    }
}
