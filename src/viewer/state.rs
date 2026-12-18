use std::{
    collections::BTreeSet,
    path::PathBuf,
    sync::{Arc, Mutex, RwLock},
    time::Duration,
};

use reqwest::Client;

use super::known_documents::KnownDocuments;
use crate::{
    markdown::{render, render_standalone_plantuml, Diagram, RenderedDocument},
    source_link::{
        read_bounded_utf8_file, read_bounded_utf8_from_file, SourceLinkResolver, SourceResolution,
        MAX_SOURCE_SIZE,
    },
    target::{document_kind, DocumentKind, MarkdownDocument},
};

const REFRESH_INTERVAL: Duration = Duration::from_millis(500);
const MAX_ADMITTED_DOCUMENTS: usize = 1024;

struct DocumentStore {
    documents: Vec<ViewerDocument>,
    known_documents: KnownDocuments,
    known_document_ids: BTreeSet<String>,
    admitted_count: usize,
}

impl DocumentStore {
    fn push_admitted(&mut self, expected_index: usize, document: ViewerDocument) -> usize {
        debug_assert_eq!(self.documents.len(), expected_index);
        let identifier = document.identifier.clone();
        self.documents.push(document);
        self.known_documents
            .insert(identifier.clone(), expected_index);
        self.known_document_ids.insert(identifier);
        self.admitted_count += 1;
        expected_index
    }
}

enum AdmissionSlot {
    Existing(usize),
    Ready {
        next_index: usize,
        known_ids: BTreeSet<String>,
    },
    CapReached,
}

pub(super) struct ViewerState {
    store: RwLock<DocumentStore>,
    admission_lock: Mutex<()>,
    source_links: SourceLinkResolver,
    pub(super) initial_document: usize,
    pub(super) client: Client,
    pub(super) plantuml_server: String,
    pub(super) session_token: String,
}

impl ViewerState {
    pub(super) fn known_document_index(&self, document_id: &str) -> Option<usize> {
        self.store
            .read()
            .expect("viewer document store lock should not be poisoned")
            .known_documents
            .index(document_id)
    }

    pub(super) fn document_revision(&self, document_id: usize) -> Option<u64> {
        self.store
            .read()
            .expect("viewer document store lock should not be poisoned")
            .documents
            .get(document_id)
            .map(|document| document.revision)
    }

    pub(super) fn rendered_document_snapshot(
        &self,
        document_id: usize,
    ) -> Option<(String, String, u64)> {
        self.store
            .read()
            .expect("viewer document store lock should not be poisoned")
            .documents
            .get(document_id)
            .map(|document| {
                (
                    document.identifier.clone(),
                    document.rendered.html.clone(),
                    document.revision,
                )
            })
    }

    pub(super) fn diagram_source(&self, document_id: usize, diagram_id: usize) -> Option<Diagram> {
        self.store
            .read()
            .expect("viewer document store lock should not be poisoned")
            .documents
            .get(document_id)
            .and_then(|document| document.rendered.diagrams.get(diagram_id))
            .cloned()
    }

    pub(super) fn resolve_source_content(&self, relative_path: &str) -> SourceResolution {
        self.source_links.resolve_source_content(relative_path)
    }

    pub(super) fn source_revision(&self, relative_path: &str) -> Option<String> {
        self.source_links.source_revision(relative_path)
    }

    fn reserve_admission_slot(&self, canonical_id: &str) -> AdmissionSlot {
        let store = self
            .store
            .read()
            .expect("viewer document store lock should not be poisoned");
        if let Some(index) = store.known_documents.index(canonical_id) {
            return AdmissionSlot::Existing(index);
        }
        if store.admitted_count >= MAX_ADMITTED_DOCUMENTS {
            return AdmissionSlot::CapReached;
        }
        AdmissionSlot::Ready {
            next_index: store.documents.len(),
            known_ids: store.known_document_ids.clone(),
        }
    }

    pub(super) fn resolve_or_admit_document(&self, document_id: &str) -> Option<usize> {
        if let Some(index) = self.known_document_index(document_id) {
            return Some(index);
        }

        let (canonical_id, canonical_path, file) =
            self.source_links.resolve_authorized_path(document_id)?;
        let kind = document_kind(&canonical_path)?;

        let _admission_guard = self
            .admission_lock
            .lock()
            .expect("viewer document admission lock should not be poisoned");

        let (next_index, mut known_ids) = match self.reserve_admission_slot(&canonical_id) {
            AdmissionSlot::Existing(index) => return Some(index),
            AdmissionSlot::CapReached => return None,
            AdmissionSlot::Ready {
                next_index,
                known_ids,
            } => (next_index, known_ids),
        };

        let source = read_bounded_utf8_from_file(file, MAX_SOURCE_SIZE)?;
        known_ids.insert(canonical_id.clone());
        let rendered = render_document(
            &source,
            next_index,
            &canonical_id,
            &canonical_path,
            kind,
            &known_ids,
            &self.source_links,
        );

        let index = self
            .store
            .write()
            .expect("viewer document store lock should not be poisoned")
            .push_admitted(
                next_index,
                ViewerDocument {
                    identifier: canonical_id,
                    canonical_path,
                    source,
                    kind,
                    rendered,
                    revision: 0,
                },
            );
        Some(index)
    }

    fn refresh_known_documents(&self) {
        let documents = self
            .store
            .read()
            .expect("viewer document store lock should not be poisoned")
            .documents
            .iter()
            .enumerate()
            .map(|(document_id, document)| {
                (
                    document_id,
                    document.identifier.clone(),
                    document.canonical_path.clone(),
                    document.source.clone(),
                    document.kind,
                )
            })
            .collect::<Vec<_>>();

        for (document_id, identifier, canonical_path, stored_source, kind) in documents {
            let Some(source) = read_bounded_utf8_file(&canonical_path, MAX_SOURCE_SIZE) else {
                continue;
            };
            if source == stored_source {
                continue;
            }

            let known_document_ids = self
                .store
                .read()
                .expect("viewer document store lock should not be poisoned")
                .known_document_ids
                .clone();
            let rendered = render_document(
                &source,
                document_id,
                &identifier,
                &canonical_path,
                kind,
                &known_document_ids,
                &self.source_links,
            );
            let mut store = self
                .store
                .write()
                .expect("viewer document store lock should not be poisoned");
            let document = &mut store.documents[document_id];
            if document.source == stored_source {
                document.replace(source, rendered);
            }
        }
    }
}

struct ViewerDocument {
    identifier: String,
    canonical_path: PathBuf,
    source: String,
    kind: DocumentKind,
    rendered: RenderedDocument,
    revision: u64,
}

impl ViewerDocument {
    fn replace(&mut self, source: String, rendered: RenderedDocument) {
        self.source = source;
        self.rendered = rendered;
        self.revision += 1;
    }
}

pub(super) fn viewer_state(
    document_root: PathBuf,
    documents: Vec<MarkdownDocument>,
    initial_document: usize,
    client: Client,
    plantuml_server: String,
    session_token: String,
) -> Arc<ViewerState> {
    let known_documents = KnownDocuments::new(
        documents
            .iter()
            .enumerate()
            .map(|(index, document)| (document.identifier.clone(), index)),
    );
    let source_links = SourceLinkResolver::new(document_root);
    let known_document_ids = documents
        .iter()
        .map(|document| document.identifier.clone())
        .collect();
    let documents = documents
        .into_iter()
        .enumerate()
        .map(|(document_id, document)| {
            let rendered = render_document(
                &document.source,
                document_id,
                &document.identifier,
                &document.canonical_path,
                document.kind,
                &known_document_ids,
                &source_links,
            );
            ViewerDocument {
                identifier: document.identifier,
                canonical_path: document.canonical_path,
                source: document.source,
                kind: document.kind,
                rendered,
                revision: 0,
            }
        })
        .collect();

    Arc::new(ViewerState {
        store: RwLock::new(DocumentStore {
            documents,
            known_documents,
            known_document_ids,
            admitted_count: 0,
        }),
        admission_lock: Mutex::new(()),
        source_links,
        initial_document,
        client,
        plantuml_server,
        session_token,
    })
}

fn render_document(
    source: &str,
    document_id: usize,
    identifier: &str,
    canonical_path: &std::path::Path,
    kind: DocumentKind,
    known_documents: &BTreeSet<String>,
    source_links: &SourceLinkResolver,
) -> RenderedDocument {
    match kind {
        DocumentKind::Markdown => render(
            source,
            document_id,
            identifier,
            canonical_path,
            known_documents,
            source_links,
        ),
        DocumentKind::PlantUml => render_standalone_plantuml(document_id, source),
    }
}

pub(super) async fn watch_documents(state: Arc<ViewerState>) {
    let mut interval = tokio::time::interval(REFRESH_INTERVAL);
    loop {
        interval.tick().await;
        state.refresh_known_documents();
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, path::PathBuf};

    use super::{viewer_state, MAX_ADMITTED_DOCUMENTS};
    use crate::{
        plantuml::PUBLIC_SERVER,
        source_link::MAX_SOURCE_SIZE,
        target::{DocumentKind, MarkdownDocument},
        viewer::rendering::renderer_client,
    };

    fn test_server() -> String {
        PUBLIC_SERVER.to_owned()
    }

    fn file_backed_test_document(path: PathBuf, source: &str) -> MarkdownDocument {
        MarkdownDocument {
            identifier: "README.md".to_owned(),
            canonical_path: path,
            source: source.to_owned(),
            kind: DocumentKind::Markdown,
        }
    }

    fn temporary_document_path(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("lens-viewer-{}-{name}.md", std::process::id()))
    }

    #[test]
    fn changed_known_document_then_updates_rendering_and_revision() {
        // Arrange
        let path = temporary_document_path("changed-document");
        fs::write(&path, "# Before refresh").expect("test document should be writable");
        let state = viewer_state(
            path.parent()
                .expect("test document should have a parent")
                .to_path_buf(),
            vec![file_backed_test_document(path.clone(), "# Before refresh")],
            0,
            renderer_client().expect("test client should initialize"),
            test_server(),
            "test-session-token".to_owned(),
        );
        fs::write(&path, "# After refresh\n\nChanged content.")
            .expect("test document should update");

        // Act
        state.refresh_known_documents();

        // Assert
        let revision = state.document_revision(0);
        let store = state
            .store
            .read()
            .expect("viewer document store lock should not be poisoned");
        assert_eq!(revision, Some(1));
        assert!(store.documents[0].rendered.html.contains("After refresh"));
        assert!(store.documents[0]
            .rendered
            .html
            .contains("Changed content."));
        fs::remove_file(path).expect("test document should be removable");
    }

    #[test]
    fn unreadable_known_document_then_retains_last_rendering_and_revision() {
        // Arrange
        let path = temporary_document_path("unreadable-document");
        fs::write(&path, "# Readable document").expect("test document should be writable");
        let state = viewer_state(
            path.parent()
                .expect("test document should have a parent")
                .to_path_buf(),
            vec![file_backed_test_document(
                path.clone(),
                "# Readable document",
            )],
            0,
            renderer_client().expect("test client should initialize"),
            test_server(),
            "test-session-token".to_owned(),
        );
        fs::remove_file(&path).expect("test document should be removable");

        // Act
        state.refresh_known_documents();

        // Assert
        let revision = state.document_revision(0);
        let store = state
            .store
            .read()
            .expect("viewer document store lock should not be poisoned");
        assert_eq!(revision, Some(0));
        assert!(store.documents[0]
            .rendered
            .html
            .contains("Readable document"));
    }

    #[test]
    fn changed_document_source_link_then_reuses_session_root() {
        // Arrange
        let root =
            std::env::temp_dir().join(format!("lens-viewer-source-link-{}", std::process::id()));
        let document_path = root.join("docs/README.md");
        let source_path = root.join("src/lib.rs");
        fs::create_dir_all(
            document_path
                .parent()
                .expect("document should have a parent"),
        )
        .expect("document directory should be creatable");
        fs::create_dir_all(source_path.parent().expect("source should have a parent"))
            .expect("source directory should be creatable");
        fs::write(&document_path, "# Before refresh").expect("test document should be writable");
        fs::write(&source_path, "source").expect("test source should be writable");
        let document_path =
            fs::canonicalize(document_path).expect("test document should canonicalize");
        let root = fs::canonicalize(root).expect("test root should canonicalize");
        let state = viewer_state(
            root.clone(),
            vec![file_backed_test_document(
                document_path.clone(),
                "# Before refresh",
            )],
            0,
            renderer_client().expect("test client should initialize"),
            test_server(),
            "test-session-token".to_owned(),
        );
        fs::write(&document_path, "[Source](../src/lib.rs)").expect("test document should update");

        // Act
        state.refresh_known_documents();

        // Assert
        let store = state
            .store
            .read()
            .expect("viewer document store lock should not be poisoned");
        assert!(store.documents[0]
            .rendered
            .html
            .contains(r#"href="/source/src/lib.rs""#));
        assert!(!store.documents[0].rendered.html.contains("vscode://"));
        assert!(!store.documents[0]
            .rendered
            .html
            .contains("source-link-indicator"));
        drop(store);
        fs::remove_dir_all(root).expect("test fixture should be removable");
    }

    #[test]
    fn newly_created_document_then_admits_under_cap_and_rejects_after_cap() {
        // Arrange
        let root = std::env::temp_dir().join(format!("lens-admission-cap-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("docs")).expect("docs directory should be creatable");
        let readme_path = root.join("README.md");
        fs::write(&readme_path, "# Initial").expect("readme should be writable");
        let canonical_root = fs::canonicalize(&root).expect("root should canonicalize");
        let canonical_readme = fs::canonicalize(readme_path).expect("readme should canonicalize");
        let state = viewer_state(
            canonical_root,
            vec![file_backed_test_document(canonical_readme, "# Initial")],
            0,
            renderer_client().expect("test client should initialize"),
            test_server(),
            "test-session-token".to_owned(),
        );
        for index in 0..MAX_ADMITTED_DOCUMENTS {
            let relative = format!("docs/doc-{index}.md");
            fs::write(root.join(&relative), format!("# Doc {index}"))
                .expect("admitted doc should be writable");
            assert!(
                state.resolve_or_admit_document(&relative).is_some(),
                "admission {index} should succeed"
            );
        }
        let extra = "docs/extra.md";
        fs::write(root.join(extra), "# Extra").expect("extra doc should be writable");

        // Act
        let over_cap = state.resolve_or_admit_document(extra);
        let existing_known = state.resolve_or_admit_document("README.md");
        let existing_admitted = state.resolve_or_admit_document("docs/doc-0.md");

        // Assert
        assert_eq!(over_cap, None);
        assert_eq!(existing_known, Some(0));
        assert_eq!(existing_admitted, Some(1));
        fs::remove_dir_all(root).expect("test fixture should be removable");
    }

    #[test]
    fn newly_created_document_then_rejects_non_document_hidden_oversized_and_binary() {
        // Arrange
        let root =
            std::env::temp_dir().join(format!("lens-admission-reject-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("src")).expect("src directory should be creatable");
        let readme_path = root.join("README.md");
        fs::write(&readme_path, "# Initial").expect("readme should be writable");
        fs::write(root.join("src/main.rs"), "fn main() {}").expect("rs should be writable");
        fs::write(root.join(".hidden.md"), "# Hidden").expect("hidden md should be writable");
        fs::write(
            root.join("huge.md"),
            vec![b'a'; (MAX_SOURCE_SIZE as usize) + 1],
        )
        .expect("huge md should be writable");
        fs::write(root.join("corrupt.md"), b"# Bad\0md").expect("corrupt md should be writable");
        let canonical_root = fs::canonicalize(&root).expect("root should canonicalize");
        let canonical_readme = fs::canonicalize(readme_path).expect("readme should canonicalize");
        let state = viewer_state(
            canonical_root,
            vec![file_backed_test_document(canonical_readme, "# Initial")],
            0,
            renderer_client().expect("test client should initialize"),
            test_server(),
            "test-session-token".to_owned(),
        );

        // Act & Assert
        assert_eq!(state.resolve_or_admit_document("src/main.rs"), None);
        assert_eq!(state.resolve_or_admit_document(".hidden.md"), None);
        assert_eq!(state.resolve_or_admit_document("huge.md"), None);
        assert_eq!(state.resolve_or_admit_document("corrupt.md"), None);
        assert_eq!(state.resolve_or_admit_document("missing.md"), None);
        fs::remove_dir_all(root).expect("test fixture should be removable");
    }
}
