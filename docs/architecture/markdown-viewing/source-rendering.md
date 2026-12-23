---
type: "Technical Design"
title: "In-Browser Source Code Rendering and Pruning of VS Code Integration"
description: "Technical design for native in-browser source viewing, bounded on-demand document admission, and complete removal of VS Code integration."
status: "implemented"
tags: [architecture, design, source-code, viewer]
---

# Technical Design: In-Browser Source Code Rendering and Pruning of VS Code Integration

## Objective

Extend [Lens](../../../README.md) to render qualifying repository source files natively in the browser viewer, support bounded on-demand admission of newly created `.md`/`.markdown`/`.puml` documents within the session root, and **entirely remove** all VS Code URL generation, external scheme handling, and vestigial editor contracts.

## Tech Stack

- **Language / Runtime:** Rust 1.75+ (2021 edition)
- **HTTP / Loopback Server:** `axum` (v0.6.20)
- **HTML Escaping & Markdown AST:** `pulldown-cmark` (v0.13.4)
- **Styling:** Semantic HTML5 table with CSS `:target` / `.source-line-targeted` highlighting and line gutters
- **Target OS:** Cross-platform (Linux, macOS, Windows)

## Architecture Overview

```text
┌─────────────────────────────────────────────────────────────────────────────┐
│                            Markdown Document View                           │
│  [Source Link](src/markdown.rs#L42)  /  [New Doc](docs/new.md)              │
└──────────────────┬───────────────────────────────────┬──────────────────────┘
                   │ /source/...                       │ /documents/...
                   ▼                                   ▼
┌──────────────────────────────────────┐  ┌───────────────────────────────────┐
│ GET /source/*source_path             │  │ GET /documents/*document_id       │
│ 1. Session Auth (HTTP 401)           │  │ 1. Session Auth (HTTP 401)        │
│ 2. Non-doc + Path Containment (404)  │  │ 2. Lookup known_documents         │
│ 3. Single-open FD: size<=2MB, UTF-8  │  │ 3. If absent: bounded on-demand   │
│ 4. Render source or notice HTML      │  │    admission (.md/.markdown/.puml │
└──────────────────┬───────────────────┘  │    <=2MB, <=1024 docs) -> render  │
                   │                      └───────────────────────────────────┘
                   ▼
┌─────────────────────────────────────────────────────────────────────────────┐
│                        Rendered Source Code HTML Page                       │
│  - Header: Back link (← Documentation), path, line count, byte size         │
│  - Semantic Code Gutter: <tr id="L42" class="source-line">                  │
│      <td class="line-num">...</td><td class="line-code">...</td>            │
│  - Highlighting: CSS :target (#L42) + app.js .source-line-targeted (#L42-L60)│
│  - Auto-refresh: data-source-path + data-source-revision -> /source-revisions/*
│  - ZERO external editor links or vscode:// references                       │
└─────────────────────────────────────────────────────────────────────────────┘
```

## Vestigial Contract & Code Pruning Audit

1. **`src/source_link.rs`:** Delete `VSCODE_PATH_ENCODE_SET`, `fn vscode_url`, `fn has_ambiguous_vscode_position_suffix`, and all `vscode://` URL formatting tests.
2. **`src/markdown.rs`:** Delete `ResolvedLink::opens_in_vscode`, `source_link_stack`, `<span class="source-link-indicator"> (opens in VS Code)</span>`, and `:line:1` suffix translation.
3. **`src/viewer/assets/app.css`:** Delete `.source-link-indicator`.
4. **`src/viewer/assets/app.js`:** Remove `href.startsWith('vscode:')` special-case in the click handler.

## Module Contracts & Boundaries

### 1. Link Rewriter (`src/markdown.rs`)

| Link Candidate | Rewritten Destination | Notes |
|---|---|---|
| Empty path (same-doc `#fragment`) | Authored destination unchanged | No route rewrite |
| Known document in `known_documents` | `/documents/{encode_route_path(candidate)}{suffix}` | Highest precedence |
| Authorized visible regular file (`document_kind` is `Some`) | `/documents/{encode_route_path(relative_id)}{suffix}` | Covers newly created `.md`/`.markdown`/`.puml` |
| Authorized visible non-doc regular file + valid `#L<pos>` or `#L<start>-L<end>` (`1 <= start <= end`) or empty suffix | `/source/{encode_route_path(relative_id)}{suffix}` | Clean anchor, zero indicator span |
| Authorized visible non-doc regular file + invalid line fragment (`#L0`, `#Lx`, `#L60-L42`) or query suffix | Authored destination unchanged | Only non-document source links restrict suffixes; doc links preserve `#heading` and queries |
| Disallowed / hidden / symlink / missing / external / `mailto:` | Authored destination unchanged | Standard Lens 404 or browser link |

### 2. Source Authorization & Content Resolution (`src/source_link.rs`)

| Symbol | Signature / Contract | Purpose |
|---|---|---|
| `MAX_SOURCE_SIZE` | `pub(crate) const MAX_SOURCE_SIZE: u64 = 2 * 1024 * 1024;` | 2 MB cap shared by `/source/*` and document admission |
| `AuthorizedSourceFile` | `relative_identifier`, `content`, `line_count`, `byte_size`, `revision` | Validated source payload |
| `SourceResolution` | `Authorized(AuthorizedSourceFile)` / `TooLarge { relative_identifier, byte_size, max_allowed, revision }` / `Binary { relative_identifier, revision }` / `NotFoundOrUnauthorized` | Distinct outcomes matching `OC-08` precedence with atomic `revision` |
| `resolve_relative_path` | `(&self, current_document: &Path, destination: &str) -> Option<(String, PathBuf)>` | Resolves relative Markdown links under `document_root` |
| `resolve_authorized_path` | `(&self, relative_path: &str) -> Option<(String, PathBuf, File)>` | Validates decoded route path (`canonical_path.strip_prefix(&self.document_root)` as canonical ID) and returns the single-open descriptor |
| `resolve_source_content` | `(&self, relative_path: &str) -> SourceResolution` | Single-open FD check (`TooLarge` before NUL/UTF-8 `Binary`, reports `metadata.len().max(bytes.len() as u64)` on mid-read overflow) |
| `source_revision` | `(&self, relative_path: &str) -> Option<String>` | Rejects `document_kind.is_some()`, opens regular file once (readability check), returns `{mtime_secs}:{mtime_nanos}:{byte_size}` (pre-1970 falls back to `0`) |
| `encode_route_path` | `(relative_path: &str) -> String` | Percent-encodes `%`, `#`, `?`, `&`, `'`, `"`, `<`, `>`, `:`, space, controls, non-ASCII per `/` segment |

#### Authorization & Single-Open Invariants:
1. Axum `Path<String>` already percent-decodes route captures; `resolve_authorized_path` must not double-decode.
2. `resolve_authorized_path` rejects: empty path, leading/trailing `/`, empty interior segments (`//`), `\`, embedded `\0`, `Path::is_absolute` / Windows `Component::Prefix`, `.`/`..`/`.`-prefixed components, symlinks (`symlink_metadata`), non-regular files, and canonical paths outside `self.document_root`. It does **not** run `has_uri_scheme`, so POSIX filenames containing `:` (authored as `./report:section` in Markdown or requested as `/source/report:section` / `/source/report%3Asection`) round-trip cleanly while `normalize_relative_link` keeps `mailto:`/`https:`/`vscode:` schemes intact.
3. Canonical identifier normalization derives `relative_identifier` from `canonical_path.strip_prefix(&self.document_root)` using `/` separators so case-variant or duplicate path spellings map to one key.
4. `resolve_source_content` and `source_revision` reject `document_kind(&canonical_path).is_some()` as `NotFoundOrUnauthorized`/`None`, pair pre-open `symlink_metadata().is_file()` with Unix `O_NOFOLLOW | O_NONBLOCK` + `File::open` and `file.metadata()?.is_file()`. `resolve_source_content` checks `metadata.len() > MAX_SOURCE_SIZE`, reads via `file.take(MAX_SOURCE_SIZE + 1)` (returning `TooLarge` with `metadata.len().max(bytes.len() as u64)` if exceeded), and checks `bytes.contains(&0)` or `String::from_utf8(bytes)` error -> `Binary`, capturing `revision` from that same opened descriptor's `metadata`.

### 3. On-Demand Document Admission & `DocumentStore` (`src/viewer/state.rs`, `src/viewer/known_documents.rs`)

- Consolidate `documents`, `known_documents`, `known_document_ids`, and `admitted_count: usize` inside one `RwLock<DocumentStore>` on `ViewerState`, plus a dedicated `admission_lock: std::sync::Mutex<()>` on `ViewerState`.
- Define `MAX_ADMITTED_DOCUMENTS: usize = 1024`.
- `ViewerState::resolve_or_admit_document(&self, document_id: &str) -> Option<usize>` (invoked **only** by `document_view`; `document_revision` uses a read-only `known_document_index` lookup preserving `OC-04`):
  1. Fast path (read lock): return existing index if present in `known_documents`.
  2. Slow path (serialized under `admission_lock` inside `tokio::task::spawn_blocking`, never blocking normal `store.read()` readers):
     - Authorize via `source_links.resolve_authorized_path(document_id)?` -> `(canonical_id, canonical_path)`.
     - Check `store.read()` for `known_documents.index(&canonical_id)` **before** checking `admitted_count < MAX_ADMITTED_DOCUMENTS` so non-canonical spellings of already-known docs still resolve at cap.
     - Verify `crate::target::document_kind(&canonical_path)?` and `admitted_count < MAX_ADMITTED_DOCUMENTS`.
     - Single-open read (`symlink_metadata().is_file()`, `O_NOFOLLOW | O_NONBLOCK`, `file.metadata()?.is_file()`) bounded by `MAX_SOURCE_SIZE` as valid UTF-8 with no NUL bytes.
     - Brief `store.read()`: snapshot `next_index = store.documents.len()` and `known_ids = store.known_document_ids.clone()`.
     - Render outside any `store` lock via `render_document(..., next_index, ...)` so baked `/diagrams/{document_id}/{diagram_id}` URLs match `next_index`.
     - Brief `store.write()`: insert `ViewerDocument` at `next_index` (guaranteed identical to `documents.len()` under `admission_lock`), register `canonical_id` in `known_documents` and `known_document_ids`, increment `admitted_count`, and return `Some(next_index)`.
- `refresh_known_documents` snapshots tracked documents under read lock, guards file reads with non-symlink regular-file checks + `MAX_SOURCE_SIZE` cap, re-renders changed files outside any lock against the current `known_document_ids`, and applies updates under write lock.

### 4. Route Handlers (`src/viewer/routes.rs`)

| Route | Handler | Behavior |
|---|---|---|
| `GET /documents/*document_id` | `document_view` | Calls `resolve_or_admit_document`; 200 HTML or 404 `document_unavailable_page` |
| `GET /revisions/*document_id` | `document_revision` | Strictly read-only `known_document_index`; 200 `u64` or 404 |
| `GET /source/*source_path` | `source_view` | Calls `resolve_source_content` (offloaded cleanly if blocking); 200 `source_page`/`source_notice_page` or 404 |
| `GET /source-revisions/*source_path` | `source_revision` | Disjoint top-level prefix (no `matchit` collision with `/revisions/*`); 200 revision token (`Cache-Control: no-store`) or 404 |

- Axum 0.6 wildcard `Path<String>` already strips the single route delimiter `/`, so `document_view`, `source_view`, and `source_revision` pass the captured path directly to `resolve_authorized_path` without an extra `strip_prefix('/')` (ensuring `/documents//foo` and `/source//foo` retain a leading `/` and fail empty-segment validation cleanly), while offloading blocking filesystem I/O and HTML rendering via `tokio::task::spawn_blocking`.
- Both `source_page` and `source_notice_page` set `Content-Security-Policy` and `<meta name="referrer" content="no-referrer">`, and do **not** run `inject_capability` over rendered source lines.

### 5. Page Template, Script & Stylesheet (`src/viewer/page.rs`, `app.js`, `app.css`)

- `CAPABILITY_ATTRIBUTES` adds `{ tag: "a", attr: "href", url_prefix: "/source/" }`.
- `source_page` renders full `<!doctype html>` shell with `<main class="source-view" data-source-path="..." data-source-revision="..." data-session-token="...">`, header (`<a href="/?token={session_token}">← Documentation</a>`, relative path, `{line_count} lines • {byte_size}`), and `<article class="source-content"><table class="source-table"><tbody>...` with `<tr id="L{n}" class="source-line"><td class="line-num"><a href="#L{n}">{n}</a></td><td class="line-code">{escaped}</td></tr>`. Empty 0-byte files render cleanly (`0 lines`, empty table body) and `\r\n` strips `\r` consistently.
- `source_notice_page` renders full `<!doctype html>` shell with `<a href="/?token={session_token}">← Documentation</a>`, `data-source-path`, atomic `data-source-revision`, and `data-session-token="{session_token}"` so editing an oversized/binary file back to valid text auto-refreshes into source view.
- `app.js`:
  - Polls `/source-revisions/${encodeURIComponent(sourcePath)}?token=${encodeURIComponent(sessionToken)}` every 500 ms with `{ cache: 'no-store' }` and an in-flight guard; reloads on mismatch (preserving `#L...` hash); ignores non-OK (404) responses cleanly.
  - Parses `#L(\d+)-L(\d+)` on initial load and `hashchange` (clearing prior `.source-line-targeted` classes first, clamping `end` to the rendered row count, and when `1 <= start <= end` adding `.source-line-targeted` to rows `start..=end` and scrolling `L{start}` into view).
- `app.css`:
  - Adds `.source-content { overflow-x: auto; }`, `.source-table`, `.line-num`, `.line-code` (`white-space: pre`), and `.source-table tr:target, .source-table tr.source-line-targeted` amber highlight + `scroll-margin-top`.

## Security Invariants

1. **Root Containment:** Neither `/source/*` nor on-demand `/documents/*` can access files outside the canonical document root, hidden entries, or symlinks.
2. **Bounded Memory & Concurrency:** 2 MB file ceiling, 1,024 admitted-document ceiling, single-open regular-file verification (preventing FIFO hangs), and zero rendering inside `RwLock` write guards.
3. **Content-Type & XSS Defense:** Strict HTML escaping for all source content and metadata, `Content-Security-Policy` headers, and `Referrer-Policy: no-referrer`.
