---
type: "Execution Brief"
title: "Stage 4 Execution Brief: C20 In-Browser Source Code Rendering & On-Demand Document Admission"
description: "Bounded Stage 4 Builder brief for removing VS Code integration, implementing /source/* and /source-revisions/*, and adding bounded on-demand admission for newly created Markdown/PlantUML documents."
id: "EXEC-C20"
status: "ready"
tags: [execution, c20, source-rendering, builder-brief]
---

# Stage 4 Execution Brief: C20 In-Browser Source Code Rendering & On-Demand Document Admission

## Governing Specifications (Read Before Coding)
1. [AGENTS.md](../../AGENTS.md) and `/home/ccwu/foxpilot/agents/builder.md`
2. [ADR-025: In-Browser Source Code Rendering and Removal of VS Code Integration](../decisions/adr-025-in-browser-source-code-rendering.md)
3. [In-Browser Source Code Rendering Requirements](../features/markdown-viewing/source-rendering-requirements.md) (`FEAT-01-REQ-SOURCE-RENDERING`, Rules 1–6)
4. [OC-08: Request Source Document](../features/markdown-viewing/oc-07-request-source-document.md)
5. [Source Rendering Technical Design](../features/markdown-viewing/source-rendering-technical-design.md)
6. [Iteration C20 Task Board](../iterations/c10-source-code-rendering-tasks.md)

## Builder Stage 4 Isolation & Commit Rules (STRICT)
- Edit ONLY files under `src/` and `tests/`. NEVER edit, create, or stage files under `docs/`, `scratch/`, `README.md`, or `node_modules`.
- Stage ONLY explicit paths (`git add src/ tests/`). NEVER run `git add .`, `git add -A`, or wildcards.
- Commit atomically per slice (Red-Green-Refactor).
- Style:
  - **No function-body comments** in production code (express intent via names, small helpers, types, docstrings; only `// SAFETY:` on `unsafe` if ever applicable, which is not needed here).
  - Pure Production API: zero `#[cfg(test)]` backdoors in production functions; zero `#[allow(dead_code)]`.
  - Behavior-oriented tests: `<condition_or_action>_then_<observable_result>` with `// Arrange`, `// Act`, `// Assert` comments.

---

## Bounded Target Files & Exact Contracts

### 1. `src/target.rs`
- Change `fn document_kind(path: &Path) -> Option<DocumentKind>` to `pub(crate) fn document_kind(path: &Path) -> Option<DocumentKind>`.

### 2. `src/source_link.rs`
- **Delete** `VSCODE_PATH_ENCODE_SET`, `fn vscode_url`, `fn has_ambiguous_vscode_position_suffix`, and all `vscode://` URL formatting tests.
- **Constants & Types:**
  - `pub(crate) const MAX_SOURCE_SIZE: u64 = 2 * 1024 * 1024;`
  - `pub(crate) struct AuthorizedSourceFile { pub(crate) relative_identifier: String, pub(crate) canonical_path: PathBuf, pub(crate) content: String, pub(crate) line_count: usize, pub(crate) byte_size: u64, pub(crate) revision: String }`
  - `pub(crate) enum SourceResolution { Authorized(AuthorizedSourceFile), TooLarge { relative_identifier: String, byte_size: u64, max_allowed: u64, revision: String }, Binary { relative_identifier: String, revision: String }, NotFoundOrUnauthorized }`
- **`encode_route_path(relative_path: &str) -> String`:**
  - Percent-encode each `/` segment using a segment `AsciiSet` covering `%`, `#`, `?`, `&`, `'`, `"`, `<`, `>`, `:`, space, `CONTROLS`, and non-ASCII bytes while keeping `/` separators unencoded (`src/example file.rs` -> `src/example%20file.rs`, `report:section` -> `report%3Asection`).
- **`SourceLinkResolver` methods:**
  - `pub(crate) fn resolve_relative_path(&self, current_document: &Path, destination: &str) -> Option<(String, PathBuf)>`
    - Uses `identifier_relative_to(&self.document_root, current_document)` and `normalize_relative_link(&current_document, destination)` (which retains `has_uri_scheme` so `mailto:`, `https:`, `vscode:` stay preserved while `./report:section` or `src/report:section` works).
    - Walks components rejecting `.`-prefixed hidden parts, symlinks (`symlink_metadata`), non-dirs/non-files, opens/canonicalizes and checks `canonical_path.starts_with(&self.document_root)`.
    - Returns canonical root-relative identifier via `identifier_relative_to(&self.document_root, &canonical_path)` paired with `canonical_path`.
  - `pub(crate) fn resolve_authorized_path(&self, relative_path: &str) -> Option<(String, PathBuf)>`
    - **Do NOT double-decode** (Axum `Path<String>` already percent-decodes).
    - **Do NOT call `has_uri_scheme`** (so POSIX filenames containing `:` like `report:section` succeed via `/source/report:section` and `/source/report%3Asection`).
    - Reject: empty string, leading `/` or trailing `/`, empty segments (`//`), `\`, embedded `\0`, `Path::new(relative_path).is_absolute()`, Windows `Component::Prefix`, `.`, `..`, `.`-prefixed hidden components, symlinks, non-regular files, and canonical paths outside `self.document_root`.
    - Return canonical identifier derived from `canonical_path.strip_prefix(&self.document_root)` with `/` separators, plus `canonical_path`.
  - Single-open regular-file helper (`open_regular_file(path: &Path) -> Option<File>`):
    - Check `fs::symlink_metadata(path).ok()?.file_type().is_file()` (not symlink, not dir, not FIFO).
    - On Unix, open with `OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(path)` (and on non-Unix `File::open(path)`).
    - Verify `file.metadata().ok()?.is_file()`.
  - Revision formatting (`revision_from_metadata(metadata: &fs::Metadata) -> String`):
    - Compute `metadata.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).unwrap_or_default()` (clean fallback to `0` for pre-1970 timestamps) and format `format!("{}:{}:{}", duration.as_secs(), duration.subsec_nanos(), metadata.len())`.
  - `pub(crate) fn resolve_source_content(&self, relative_path: &str) -> SourceResolution`:
    - Call `resolve_authorized_path(relative_path)` -> if `None`, return `NotFoundOrUnauthorized`.
    - Reject `crate::target::document_kind(&canonical_path).is_some()` -> `NotFoundOrUnauthorized` (`OC-08` precedence).
    - Open via `open_regular_file(&canonical_path)` and read `metadata = file.metadata()` -> if fail, `NotFoundOrUnauthorized`.
    - Capture `revision = revision_from_metadata(&metadata)` and `meta_len = metadata.len()` from that same descriptor.
    - If `meta_len > MAX_SOURCE_SIZE`, return `TooLarge { relative_identifier, byte_size: meta_len, max_allowed: MAX_SOURCE_SIZE, revision }` immediately (precedence over Binary!).
    - Read via `file.take(MAX_SOURCE_SIZE + 1)`. If `bytes.len() as u64 > MAX_SOURCE_SIZE`, return `TooLarge { relative_identifier, byte_size: meta_len.max(bytes.len() as u64), max_allowed: MAX_SOURCE_SIZE, revision }`.
    - If `bytes.contains(&0)` or `String::from_utf8(bytes)` fails, return `Binary { relative_identifier, revision }`.
    - Compute `line_count` consistently with `source_page` (0 for `""`, otherwise split lines handling `\r\n` and trailing `\n` without losing lines or counting a phantom trailing empty line after final `\n` — match table row count!).
  - `pub(crate) fn source_revision(&self, relative_path: &str) -> Option<String>`:
    - `resolve_authorized_path(relative_path)` -> reject `document_kind(&canonical_path).is_some()` -> `open_regular_file(&canonical_path)` -> `file.metadata()` -> `Some(revision_from_metadata(&metadata))`.
  - Expose a bounded UTF-8 document reader helper (e.g., `pub(crate) fn read_bounded_utf8_file(path: &Path, max_bytes: u64) -> Option<String>`) using `open_regular_file`, `metadata.len() <= max_bytes`, `take(max_bytes + 1)`, `!bytes.contains(&0)`, and `String::from_utf8(bytes)` so `ViewerState` reuses it for both on-demand admission and `refresh_known_documents`.

### 3. `src/markdown.rs`
- Remove `opens_in_vscode`, `ResolvedLink` wrapper if trivial (`resolve_link(...) -> String`), `source_link_stack`, and `<span class="source-link-indicator"> (opens in VS Code)</span>`.
- Update `resolve_link`:
  1. Split `(path, suffix)` via `split_link_suffix(destination)`. If `path.is_empty()`, return `destination.to_owned()`.
  2. If `normalize_relative_link(current_document, path)` yields `candidate` in `known_documents`, return `format!("/documents/{}{suffix}", encode_route_path(&candidate))`.
  3. Else call `source_links.resolve_relative_path(current_document_path, path)`:
     - If `Some((relative_id, canonical_path))`:
       - If `crate::target::document_kind(&canonical_path).is_some()`: return `format!("/documents/{}{suffix}", encode_route_path(&relative_id))` (preserves heading fragments & queries on `.md`/`.markdown`/`.puml`, never `/source/...`).
       - Else if `is_valid_source_suffix(suffix)` (empty, `#L<pos>`, or `#L<start>-L<end>` where `1 <= start <= end`): return `format!("/source/{}{suffix}", encode_route_path(&relative_id))`.
       - Else (malformed `#L0`, `#Lx`, `#L60-L42`, or `?query` on non-doc source link): return `destination.to_owned()`.
     - If `None`: return `destination.to_owned()`.
- Update tests in `src/markdown.rs` (including existing `source_link_with_line_fragment_*` and adding `#L10-L20`, `#L60-L42`, `?raw=1`, `./report:section` -> `/source/report%3Asection`, spaced path, and newly created `.md`/`.puml` -> `/documents/...`).

### 4. `src/viewer/known_documents.rs` & `src/viewer/state.rs`
- Add `pub(super) fn insert(&mut self, identifier: String, index: usize)` on `KnownDocuments`.
- Consolidate `documents`, `known_documents`, `known_document_ids`, and `admitted_count: usize` into `struct DocumentStore` inside `store: RwLock<DocumentStore>` on `ViewerState`, plus `admission_lock: std::sync::Mutex<()>`.
- `pub(super) const MAX_ADMITTED_DOCUMENTS: usize = 1024;`
- Provide `ViewerState` methods:
  - `pub(super) fn known_document_index(&self, document_id: &str) -> Option<usize>` (read-only lookup for `document_revision`).
  - `pub(super) fn document_revision(&self, document_id: usize) -> Option<u64>`
  - `pub(super) fn rendered_document_snapshot(&self, document_id: usize) -> Option<(String, String, u64)>` (or similar helper returning `(identifier, html, revision)` so `routes.rs` keeps locks minimal).
  - `pub(super) fn resolve_or_admit_document(&self, document_id: &str) -> Option<usize>`:
    1. Fast path (read lock on `self.store`): if `store.known_documents.index(document_id)` is `Some(idx)` -> return `Some(idx)`.
    2. Slow path: lock `self.admission_lock` (`Mutex<()>`):
       - Authorize via `self.source_links.resolve_authorized_path(document_id)?` -> `(canonical_id, canonical_path)`.
       - Acquire brief read lock on `self.store`:
         - If `store.known_documents.index(&canonical_id)` is `Some(idx)` -> return `Some(idx)` (**before** cap check!).
         - If `store.admitted_count >= MAX_ADMITTED_DOCUMENTS` -> return `None`.
         - `next_index = store.documents.len()`, `known_ids = store.known_document_ids.clone()`. (Drop read lock.)
       - Verify `let kind = crate::target::document_kind(&canonical_path)?;`.
       - Read bounded UTF-8 text (`read_bounded_utf8_file(&canonical_path, MAX_SOURCE_SIZE)?`, rejecting `> 2 MB`, NUL bytes, non-UTF-8).
       - Render outside `self.store` locks: insert `canonical_id` into `known_ids` copy if helpful or render with `known_ids`, wait — including `canonical_id` in `known_ids` lets self-links inside the admitted doc resolve cleanly!
       - Acquire brief write lock on `self.store`: assert/verify `store.documents.len() == next_index` (guaranteed by `admission_lock`), push `ViewerDocument`, insert into `known_documents` and `known_document_ids`, increment `store.admitted_count`, return `Some(next_index)`.
  - `pub(super) fn resolve_source_content(&self, relative_path: &str) -> SourceResolution` and `pub(super) fn source_revision(&self, relative_path: &str) -> Option<String>` delegating to `self.source_links`.
- Update `refresh_known_documents`:
  - Snapshot tracked entries under read lock, read with `read_bounded_utf8_file(&canonical_path, MAX_SOURCE_SIZE)` (so symlink swaps / >2 MB growth / FIFOs never OOM or hang), re-render outside locks against current `known_document_ids`, and update under write lock.
- Update `changed_document_source_link_then_reuses_session_root` (line 324 of `state.rs`) to assert `/source/` without `vscode://` or `source-link-indicator`, and add tests for on-demand `.md`/`.puml` admission, concurrent/cap behavior, and rejection of `.rs`/hidden/symlink/oversized/binary docs.

### 5. `src/viewer/page.rs`
- Add `CapabilityAttribute { tag: "a", attr: "href", url_prefix: "/source/" }` to `CAPABILITY_ATTRIBUTES`.
- Add `source_page(relative_path, content, line_count, byte_size, revision, session_token) -> String`:
  - Full `<!doctype html>` shell with `<meta name="referrer" content="no-referrer">`, `/app.css?token={session_token}`, `/app.js?token={session_token}` (no need for KaTeX/Mermaid scripts on source views, or reuse a clean `source_shell` helper).
  - `<main class="source-view" data-source-path="{escaped_path}" data-source-revision="{escaped_rev}" data-session-token="{session_token}">`
  - `<header class="document-header"><p class="eyebrow"><a href="/?token={session_token}">← Documentation</a></p><div class="source-header-row"><h1>{escaped_path}</h1><span class="source-meta">{line_count} lines • {formatted_size}</span></div></header>`
  - `<article class="source-content"><table class="source-table"><tbody>...` with `<tr id="L{n}" class="source-line"><td class="line-num"><a href="#L{n}">{n}</a></td><td class="line-code">{escaped_line}</td></tr>`.
  - Handle 0-byte empty files cleanly (`0 lines`, empty `<tbody>`) and strip `\r` on `\r\n` lines cleanly.
  - **Do NOT** run `inject_capability` over rendered source lines.
  - Zero `vscode://` or `(opens in VS Code)`.
- Add `source_notice_page(relative_path, heading, message, revision, session_token) -> String`:
  - Same full `<!doctype html>` shell with `<main class="source-view source-notice" data-source-path="{escaped_path}" data-source-revision="{escaped_rev}" data-session-token="{session_token}">`, `<a href="/?token={session_token}">← Documentation</a>`, `<h1>{escaped_path}</h1>`, and escaped notice message (`"File size (10.0 MB) exceeds maximum supported view limit (2.0 MB)."` / `"Binary file cannot be displayed as text."`).

### 6. `src/viewer/routes.rs`
- Register:
  - `.route("/source/*source_path", get(source_view))`
  - `.route("/source-revisions/*source_path", get(source_revision))`
- In `document_view`, `document_revision`, `source_view`, and `source_revision`:
  - Strip at most ONE leading `/` (`path.strip_prefix('/').unwrap_or(&path)`, NOT `trim_start_matches('/')`) so `//foo` fails empty-segment checks consistently.
  - `document_view`: run `tokio::task::spawn_blocking(move || state_clone.resolve_or_admit_document(&document_id)).await` -> 200 HTML or 404 `not_found`.
  - `document_revision`: remain strictly read-only (`state.known_document_index(document_id)`).
  - `source_view`: offload `state_clone.resolve_source_content(&source_path)` via `tokio::task::spawn_blocking` -> return 200 (`CONTENT_SECURITY_POLICY` + `Html(source_page / source_notice_page)`) or 404 `not_found`.
  - `source_revision`: offload `state_clone.source_revision(&source_path)` via `tokio::task::spawn_blocking` -> return 200 (`Cache-Control: no-store` + revision string) or 404 `not_found`.
- Add integration tests for all routes (200 source + lines + token, 401 unauth, 404 traversal/hidden/symlink/dir/missing/double-slash/`.md`, 200 binary notice + refresh attrs, 200 >2 MB notice + refresh attrs, `/revisions/source/guide.md` collision guard vs `/source-revisions/*`, on-demand `.md` admission + read-only `/revisions/*`).

### 7. `src/viewer/assets/app.css` & `src/viewer/assets/app.js`
- `app.css`:
  - Remove `.source-link-indicator`.
  - Add `.source-header-row`, `.source-meta`, `.source-content { overflow-x: auto; border: 1px solid #b6b0a4; background: #fffdf8; }`, `.source-table`, `.line-num`, `.line-num a`, `.line-code { padding: 0 16px; white-space: pre; }`, `.source-table tr:target, .source-table tr.source-line-targeted` amber highlight + `scroll-margin-top`, and `.source-notice-body` styling.
- `app.js`:
  - Remove `|| href.startsWith('vscode:')` in click handler.
  - Add source/notice revision poller: when `document.querySelector('[data-source-path][data-source-revision]')` exists, poll `/source-revisions/${encodeURIComponent(sourcePath)}${tokenParam}` every 500 ms with `{ cache: 'no-store' }` and an in-flight guard (`inFlight` boolean); ignore `!response.ok` cleanly; reload on mismatch (preserving `#L...`).
  - Add `highlightSourceRange()` called on initial load and `window.addEventListener('hashchange', highlightSourceRange)`:
    - Always remove `.source-line-targeted` from all previously highlighted rows first.
    - Match `^#L(\d+)-L(\d+)$` in `window.location.hash`; parse `start`, `end`, clamp `end` to the rendered `.source-table tbody tr` count, verify `1 <= start <= end`, add `.source-line-targeted` to `L{i}` for `start..=end`, and `scrollIntoView({ block: 'center' })` on `L{start}` during initial load or `hashchange`.

### 8. `tests/browser/lens.spec.mjs`
- Remove `function vscodeUrl(path)` and obsolete ADR-021 tests (`source_link_inside_root_then_renders_accessible_vscode_destination`, `source_link_then_does_not_add_source_content_route`).
- Preserve assertions that `/documents/src/example.rs` and `/documents/.private.md` return HTTP 404.
- Keep `disallowed_source_links_then_preserve_authored_destinations` and `document_external_and_fragment_links_then_preserve_browser_destinations` green.
- Add comprehensive Playwright tests:
  - `source_link_inside_root_then_opens_in_browser_source_view_without_vscode_indicator` (including `#L1` and `#L1-L2` range highlighting, `← Documentation` back link, zero `(opens in VS Code)`, zero `vscode://` on source links, spaced path `src/example%20file.rs`).
  - `source_view_live_refresh_then_updates_content_and_preserves_line_hash`
  - `binary_and_oversized_source_files_then_display_notices_and_recover_on_edit`
  - `unauthorized_source_route_requests_then_return_404_or_401` (traversal, hidden, symlink, dir, `/source/README.md`, unauthenticated 401)
  - `newly_created_markdown_document_after_session_start_then_renders_as_markdown_not_source`

---

## Mandatory Verification Commands (All Must Exit 0)
1. `cargo fmt --check`
2. `RUSTFLAGS="-D warnings" cargo clippy --locked --all-targets --all-features -- -D warnings`
3. `cargo test --locked`
4. `npm run test:browser`
