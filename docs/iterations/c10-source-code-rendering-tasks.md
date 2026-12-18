---
type: "Iteration Plan & Task Board"
title: "Iteration C20: In-Browser Source Code Rendering Implementation & VS Code Pruning"
description: "Structured work packages, test specifications, and verification checklists for downstream Workers implementing in-browser source rendering, on-demand document admission, and VS Code removal."
id: "C20"
status: "ready"
tags: [iteration, tasks, planning, worker-handoff]
---

# Iteration C20: In-Browser Source Code Rendering & VS Code Pruning

## Overview

This task board breaks the architectural specification of [ADR-025](../decisions/adr-025-in-browser-source-code-rendering.md), [FEAT-01-REQ-SOURCE-RENDERING](../features/markdown-viewing/source-rendering-requirements.md), [SSD-08](../features/markdown-viewing/ssd-07-view-source-file.md), [OC-08](../features/markdown-viewing/oc-07-request-source-document.md), and [Technical Design](../features/markdown-viewing/source-rendering-technical-design.md) into 4 discrete, test-driven vertical slices for execution by downstream Workers.

---

## Work Packages & Execution Slices

### Slice 1: Source Content Authorization, Document Path Helpers & Prune Vestigial Helpers (`src/target.rs`, `src/source_link.rs`)

**Objective:** Extend `SourceLinkResolver` to read and authorize source file contents safely via single-open descriptor validation, expose shared relative/authorized path helpers and segment-wise route encoding, expose `pub(crate) fn document_kind` in `src/target.rs`, and prune dead VS Code URL helpers.

- [ ] **Task 1.1:** Expose `pub(crate) fn document_kind(path: &Path) -> Option<DocumentKind>` in `src/target.rs`.
- [ ] **Task 1.2:** Define `AuthorizedSourceFile`, `SourceResolution` (with atomic `revision` on `TooLarge` and `Binary`), `MAX_SOURCE_SIZE`, and `encode_route_path` (encoding `%`, `#`, `?`, `&`, `'`, `"`, `<`, `>`, `:`, space, controls, non-ASCII per segment) in `src/source_link.rs`.
- [ ] **Task 1.3:** Implement `SourceLinkResolver::resolve_relative_path`, `resolve_authorized_path` (no double-decode, no `has_uri_scheme` so POSIX `:` filenames work, rejects `//` / trailing `/` / `\0` / `\` / absolute / `.` / `..` / hidden / symlinks, returns canonical `strip_prefix` ID), `resolve_source_content` (rejects `document_kind.is_some()`, single-open FD check with `O_NOFOLLOW | O_NONBLOCK`, `file.take(MAX_SOURCE_SIZE + 1)` reporting `metadata.len().max(bytes.len() as u64)`, NUL + UTF-8 check, atomic `revision`), and `source_revision` (rejects `document_kind.is_some()`, single-open FD readability check, `{mtime_secs}:{mtime_nanos}:{byte_size}` with pre-epoch fallback).
- [ ] **Task 1.4:** Prune vestigial VS Code code from `src/source_link.rs`:
  - Remove `VSCODE_PATH_ENCODE_SET`, `fn vscode_url`, and `fn has_ambiguous_vscode_position_suffix`.
- [ ] **Task 1.5:** Write 3A unit tests (`<condition_or_action>_then_<observable_result>`):
  - `valid_repository_source_file_then_resolves_content_and_metadata`
  - `posix_colon_filename_then_resolves_authorized_path`
  - `target_outside_document_root_then_returns_not_found`
  - `hidden_target_path_then_returns_not_found`
  - `symlinked_file_target_then_returns_not_found`
  - `markdown_or_plantuml_target_then_returns_not_found_for_source_content`
  - `file_at_size_limit_then_resolves_and_over_limit_returns_too_large`
  - `oversized_binary_file_then_returns_too_large_before_binary_check`
  - `binary_file_with_null_bytes_and_invalid_utf8_then_returns_binary`
  - `special_character_path_then_encodes_route_segments`

---

### Slice 2: Markdown Link Rewriting & Prune Indicator (`src/markdown.rs`)

**Objective:** Transition relative link rewriting to `/source/...` destinations (and `/documents/...` for all qualifying `.md`/`.markdown`/`.puml` files including newly created ones) and prune all VS Code indicator scaffolding.

- [ ] **Task 2.1:** Update `resolve_link` in `src/markdown.rs`:
  - Preserve discovered document routes (`/documents/{encode_route_path}{suffix}`) as highest precedence.
  - When `source_links.resolve_relative_path` matches a file whose `document_kind(&canonical_path).is_some()` (newly created `.md`/`.markdown`/`.puml`), rewrite to `/documents/{encode_route_path}{suffix}` — never `/source/...`.
  - When target qualifies as a non-document regular source file with empty suffix, `#L<pos>`, or `#L<start>-L<end>` (`1 <= start <= end`), rewrite to `/source/{encode_route_path}{suffix}`; invalid fragments (`#L0`, `#Lx`, `#L60-L42`) and queries preserve authored destinations.
  - Remove `opens_in_vscode` field from `ResolvedLink`, `source_link_stack`, and `<span class="source-link-indicator"> (opens in VS Code)</span>`.
- [ ] **Task 2.2:** Update `tests` in `src/markdown.rs`:
  - `relative_source_link_then_rewrites_to_source_route_without_vscode_indicator`
  - `source_link_with_line_and_range_fragments_then_preserves_fragment_on_source_route`
  - `source_link_with_invalid_line_or_inverted_range_then_preserves_authored_destination`
  - `known_markdown_document_then_retains_documents_route_precedence`
  - `newly_created_markdown_and_plantuml_files_then_rewrite_to_documents_route`

---

### Slice 3: On-Demand Document Admission, Loopback Source Route & Rendering (`src/viewer/`)

**Objective:** Consolidate `ViewerState` into `RwLock<DocumentStore>`, support bounded on-demand admission of newly created `.md`/`.markdown`/`.puml` files in `document_view` (keeping `document_revision` read-only), implement `/source/*source_path` and `/source-revisions/*source_path`, and render semantic line-numbered HTML.

- [ ] **Task 3.1:** Add `KnownDocuments::insert` in `src/viewer/known_documents.rs`, consolidate `DocumentStore` (`admitted_count: usize`) + `admission_lock: Mutex<()>` in `src/viewer/state.rs`, implement `ViewerState::resolve_or_admit_document` (`<= 2 MB`, `<= 1024` admitted docs checked after canonical lookup, rendering outside `store` locks at committed index), and guard `refresh_known_documents` with regular-file/non-symlink/size checks. Update `changed_document_source_link_then_reuses_session_root` to assert `/source/` instead of `vscode://`.
- [ ] **Task 3.2:** Add `source_page` and `source_notice_page` in `src/viewer/page.rs`:
  - Full `<!doctype html>` shell with `<meta name="referrer" content="no-referrer">`, `/app.css?token=...`, `/app.js?token=...`, `<a href="/?token={session_token}">← Documentation</a>`, and file metadata; skip `inject_capability` on source markup.
  - Emit `data-source-path`, atomic `data-source-revision`, and `data-session-token` on both `source_page` and `source_notice_page`.
  - Format code in semantic table with `<tr id="L{n}" class="source-line"><td class="line-num"><a href="#L{n}">{n}</a></td><td class="line-code">...</td></tr>` (handling 0-byte files and CRLF cleanly).
  - Contain ZERO VS Code references.
- [ ] **Task 3.3:** Update `inject_capability` in `src/viewer/page.rs` to append `?token={session_token}` to `href="/source/..."` URLs.
- [ ] **Task 3.4:** Add Axum routes in `src/viewer/routes.rs`:
  - `GET /source/*source_path` -> `source_view` (strip at most one leading `/`, offload blocking I/O via `spawn_blocking`)
  - `GET /source-revisions/*source_path` -> `source_revision` (disjoint prefix, zero collision with `/revisions/source/...` document paths, strip at most one leading `/`, offload blocking I/O)
  - Update `document_view` to strip at most one leading `/` and use `resolve_or_admit_document` (via `spawn_blocking`) while keeping `document_revision` strictly read-only.
- [ ] **Task 3.5:** Add CSS styles in `src/viewer/assets/app.css`:
  - `.source-content { overflow-x: auto; }`, `.source-table`, `.line-num`, `.line-code`, `.source-table tr:target, .source-table tr.source-line-targeted` amber highlight, and remove `.source-link-indicator`.
- [ ] **Task 3.6:** Write unit & integration route tests in `src/viewer/state.rs`, `src/viewer/page.rs`, and `src/viewer/routes.rs`:
  - `authenticated_request_to_valid_source_then_returns_html_with_lines_and_token`
  - `unauthenticated_request_to_source_then_returns_unauthorized`
  - `request_to_unauthorized_source_or_markdown_document_then_returns_document_unavailable_page`
  - `request_to_binary_file_then_returns_binary_notice_with_refresh_attributes`
  - `request_to_oversized_file_then_returns_size_limit_notice_with_refresh_attributes`
  - `document_under_source_directory_then_uses_document_revision_without_collision`
  - `newly_created_markdown_document_then_admits_on_view_and_keeps_revision_readonly_until_admitted`
  - `newly_created_hidden_or_oversized_markdown_document_then_returns_not_found`

---

### Slice 4: Live Refresh, Range Highlighting, Browser Tests & Verification (`src/viewer/assets/app.js`, `tests/browser/lens.spec.mjs`)

**Objective:** Wire up client-side range-fragment highlighting, auto-refresh over `/source-revisions/*` with an in-flight guard, remove VS Code click-handler special case, update Playwright browser tests, and conduct full verification.

- [ ] **Task 4.1:** Update `app.js`:
  - Highlight and scroll `#L{start}-L{end}` ranges on load and `hashchange` via `.source-line-targeted` (clearing prior range highlights on every `hashchange` and clamping `end` to the rendered row count).
  - Poll `/source-revisions/${encodeURIComponent(sourcePath)}?token=${encodeURIComponent(sessionToken)}` with an in-flight guard when `main[data-source-path][data-source-revision]` is active; ignore non-OK responses cleanly.
  - Remove `vscode:` check in click handler.
- [ ] **Task 4.2:** Update `tests/browser/lens.spec.mjs` to remove `vscodeUrl` and obsolete ADR-021 assertions (preserving `/documents/src/example.rs` -> 404 and `/documents/.private.md` -> 404), and add Playwright tests for in-browser source viewing, `#L1-L2` range highlighting, live source refresh (retaining `#L1`), binary/oversized notices + notice recovery, unauthorized 404s, and newly created Markdown documents rendering under `/documents/...`.
- [ ] **Task 4.3:** Run full repository lint and test verification:
  - `cargo fmt --check`
  - `RUSTFLAGS="-D warnings" cargo clippy --locked --all-targets --all-features -- -D warnings`
  - `cargo test --locked`
  - `npm run test:browser`

---

## Acceptance Criteria Checklist

- [ ] Clicking a relative source link in a rendered Markdown document navigates to `/source/...` in the same browser session.
- [ ] Clicking a relative link to a newly created `.md`/`.markdown`/`.puml` document routes to `/documents/...` and renders formatted documentation.
- [ ] No `(opens in VS Code)` indicator text or `vscode://` URLs are generated anywhere in markup or headers.
- [ ] The rendered source view contains line numbers, clickable `#L{n}` anchors, and highlights both `#L{n}` and `#L{start}-L{end}`.
- [ ] Files larger than 2 MB display a clean size warning without reading unbounded content or crashing.
- [ ] Binary files (`<= 2 MB`) display a clean binary asset notice.
- [ ] Directory traversal attempts, hidden paths, symlinks, and direct `/source/*.md` requests return HTTP 404.
- [ ] Live refresh automatically updates source and notice views via `/source-revisions/*` while preserving `#L...` hashes.
