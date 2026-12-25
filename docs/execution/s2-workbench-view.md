---
type: "Execution Plan"
title: "Slice 2 Execution Brief: Workbench Router, Docs-First Sidebar & Native View"
description: "Ephemeral zero-HIL execution brief for Slice 2 of lens review: standalone axum router, Docs-first changed-file sidebar, containment-checked native file rendering, PlantUML diagram proxy, capability token injection, and review.{js,css} shell."
id: "EXEC-REVIEW-WORKBENCH-S2"
status: "accepted"
tags: [execution, review-workbench, slice-2]
generated: { by: "agent/thinker", at: "2026-12-26T05:00:00+08:00" }
---

# Slice 2 Execution Brief: Workbench Router, Docs-First Sidebar & Native View

Governing specs (link-only; do not duplicate rules):
- Requirements: [REQ-REVIEW-WORKBENCH](../requirements/review-workbench.md) (`R1`, `R2`, `R3`)
- Architecture: [ARCH-REVIEW-WORKBENCH](../architecture/review-workbench.md) (`A1`, `A3`, `A8`)
- Glossary: [glossary.md](../glossary.md)
- Accepted ADRs: [ADR-002](../decisions/adr-002-loopback-viewer-scope.md), [ADR-017](../decisions/adr-017-session-plantuml-server.md), [ADR-025](../decisions/adr-025-in-browser-source-code-rendering.md), [ADR-027](../decisions/adr-027-native-parser-math-pulldown-cmark-013.md), [ADR-028](../decisions/adr-028-unix-only-platform-scope.md)

## Objective

Replace the Slice 1 readiness placeholder router in `src/review/mod.rs` with the live Slice 2 review workbench router (`src/review/routes.rs`) and embedded frontend (`src/viewer/assets/review.{js,css}`), serving the Docs-first changed-file sidebar, containment-checked native file views (Markdown, standalone PlantUML with visual/source toggle, line-numbered source, and deleted/oversized/binary notices), PlantUML SVG diagram proxy, and token-injected links preserving `?token=` on new-tab navigation.

Out of scope for Slice 2 (deferred to Slices 3–4): AST section partitioning (`review::sections`), multi-snapshot `SnapshotCache` eviction, `review::watch` polling/SSE `/review/events`, `Mark Reviewed`, sticky `Apply & Stay Here`, `POST /review/context/reload`, comments CRUD/lifecycle, `lens review export`, and `tests/browser/review.spec.mjs`.

## Exact File & Wiring Scope

1. **`src/viewer/capability.rs`**
   - Promote `inject_capability` to `pub(crate)`.
   - Add `{ tag: "img", attr: "src", url_prefix: "/review/diagrams/" }` and `{ tag: "a", attr: "href", url_prefix: "/review/view/" }` to `CAPABILITY_ATTRIBUTES`.
   - **Watchpoint #24:** Add unit tests verifying `/review/view/docs/a.md?snapshot_id=3#sec-1` appends `&token=...` before `#sec-1`, and `/review/diagrams/3/0` appends `?token=...`.

2. **`src/viewer/{page,rendering,mod}.rs`**
   - Promote `mermaid_script`, `katex_script`, `katex_stylesheet`, `format_oversized_notice_message` (`page.rs`), and `renderer_client`, `request_diagram` (`rendering.rs`) to `pub(crate)`.
   - Re-export them plus `inject_capability` as `pub(crate)` in `src/viewer/mod.rs`.

3. **`src/markdown.rs`**
   - Promote `LENS_OPTIONS` to `pub(crate)`.
   - Keep existing `render` and `render_standalone_plantuml` behavior unchanged by sharing internal helpers (`diagram_placeholder_with_url`, Markdown event loop).
   - Add `pub(crate) fn render_review_markdown(markdown: &str, current_path: &str, diagram_url_prefix: &str, diagram_key_for: impl Fn(usize) -> String, is_authorized_link: impl Fn(&str) -> bool) -> RenderedDocument` (or equivalent minimal signature) that:
     - Uses `normalize_relative_link` + `is_authorized_link` (never `SourceLinkResolver`, so tracked dotfiles like `.github/workflows/ci.yml` work under `R3`).
     - Rewrites authorized Markdown/PlantUML targets to `/review/view/{encoded}{suffix}` and authorized non-doc source targets (when `is_valid_source_suffix(suffix)` holds) to `/review/view/{encoded}{suffix}`, keeping query/fragment suffixes (`#heading`, `#L42`, `#L42-L60`).
     - Emits diagram `<img>` `src` using `"{diagram_url_prefix}/{diagram_key}"`.
   - Add `pub(crate) fn render_review_standalone_plantuml(diagram_url_prefix: &str, diagram_key: &str, source: &str) -> RenderedDocument`.

4. **`src/review/routes.rs`** (new)
   - Standalone `axum::Router` isolated from `viewer::routes::router` (`A1`, `A8`).
   - Constant-time token auth middleware accepting `?token=` or `X-Lens-Token:` (`HTTP 401` before inspecting files/state); apply `Content-Security-Policy` (`content_security_policy()`), `Referrer-Policy: no-referrer`, and `Cache-Control: no-store`.
   - Routes:
     - `GET /`: Workbench HTML shell (zero external CDNs; loads `/katex.css`, `/review.css`, `/katex.js`, `/mermaid.js`, `/review.js` with `?token=`).
     - `GET /review/files`: JSON containing `base`, `branch`, `head_sha`, `short_head`, `snapshot_id` (`1`), `branch_frozen: false`, `specs_and_docs[]`, and `code_and_tests[]`. Sort Docs-first (`docs/requirements/`, `docs/architecture/`, `docs/decisions/`, `docs/proposals/`, other `.md`/`.markdown`/`.puml`, then lexicographically) and remaining files lexicographically in `code_and_tests[]`, preserving `status` (`added`, `modified`, `deleted`, `renamed` with `old_path`).
     - `GET /review/view/*path`: Optional `?snapshot_id=` (`HTTP 409` if present and != active `SnapshotId(1)`), optional `?format=json` (SPA JSON payload vs full HTML shell with initial file preloaded for direct/new-tab navigation per **Watchpoint #20**).
       - **Watchpoint #19:** Normalize wildcard `*path` (leading slash strip, percent-decoding parity with `src/source_link.rs`) covering spaces, `%`, `#`, and POSIX `:`.
       - Changed file with `FileStatus::Deleted`: return `HTTP 200` deleted-file notice.
       - Run `containment::open_and_read_contained` inside `tokio::task::spawn_blocking`.
       - `NotFoundOrUnauthorized` → uniform `HTTP 404` with zero leakage.
       - `Oversized` → `HTTP 200` oversized notice (using `format_oversized_notice_message`).
       - `Binary` → `HTTP 200` binary notice.
       - `Text`:
         - `.md`/`.markdown` (case-insensitive): `render_review_markdown` with diagram key `<sha256(path + "\0" + idx)[..16]>` (lowercase hex), storing diagram sources in session state map for `snapshot_id = 1`; inject `?token=` via `inject_capability` (and include `?snapshot_id=1` on `/review/view/` links so token injection tests/behavior match Watchpoint #24).
         - `.puml` (case-insensitive): **Watchpoint #11** — render standalone visual diagram (`render_review_standalone_plantuml`, key `<sha256(path + "\0" + 0)[..16]>`) **plus** HTML-escaped line-numbered source (`L1..Ln`) behind a visual/source toggle; inject `?token=`.
         - Other text files: HTML-escaped line-numbered source table (`L1..Ln` anchors).
     - `GET /review/diagrams/:snapshot_id/:diagram_key`: Validate `snapshot_id == 1` (`HTTP 409` otherwise), lookup `diagram_key` (`HTTP 404` if missing), proxy SVG via `viewer::request_diagram`.
     - Embedded assets: `GET /review.js`, `GET /review.css`, `GET /katex.css`, `GET /katex.js`, `GET /mermaid.js`.

5. **`src/review/mod.rs`**
   - Replace `readiness_router` placeholder with `routes::router(state)` using `SnapshotId::new(1)`, `viewer::renderer_client()`, and normalized `request.plantuml_server`.
   - Maintain `start_review_session_with` port seams for deterministic tests (do not add `#[cfg(test)]` hooks in production code).
   - Strip `#[allow(dead_code)]` for items consumed in Slice 2 (`WorktreeSnapshot::{tracked_paths, visible_untracked_paths}`, `ReviewLaunchRequest::plantuml_server`, `containment::{MAX_REVIEW_FILE_BYTES, ContainedFileResolution, is_path_allowed, open_and_read_contained}`, `SnapshotId`, `CommitSha::short`). Update remaining Slice 3/4 scaffolding comments only if still unused.

6. **`src/viewer/assets/review.{js,css}`** (new)
   - Responsive two-pane layout: Docs-first sidebar (Specs & Docs / Code & Tests groups, status badges including `renamed` old path, empty state `No changed files relative to <base>`) + native file view pane.
   - KaTeX math rendering, Mermaid rendering, PlantUML diagram retry on error (mirroring `app.js` behavior without auto-reload polling).
   - Standalone `.puml` visual/source toggle (**Watchpoint #11**).
   - `#L42` / `#L42-L60` line highlighting and scrolling.
   - SPA link interception for `/review/view/*` fetching `?format=json` while keeping `?token=` intact on the `<a href>` attribute so middle-click / Open in New Tab works (**Watchpoint #20**).

## Implementation Watchpoints

- **#11:** Standalone `.puml` exposes both visual diagram and line-numbered source toggle.
- **#19:** Wildcard `*path` normalization and percent-decoding parity with `source_link.rs` (spaces, `%`, `#`, `:`).
- **#20:** Preserve `?token=` on `/review/view/*` anchor `href` and serve full HTML shell on non-JSON navigation.
- **#24:** Capability injection unit tests for `/review/view/...?...#...` and `/review/diagrams/...`.

## Code Hygiene & Verification Contract

- Pure Production API: zero `#[cfg(test)]` hooks in production code.
- Zero function-body comments (only mandatory `// SAFETY:` directives).
- Never modify `docs/`; stage explicit code/asset/test paths only.
- Keep Slice 2 cohesive and lean (focused on live routes, UI, and tests).
- Required verification (all must exit `0`; paste **exact** summary output into the commit message body):
  1. `cargo fmt --check`
  2. `cargo test --locked`
  3. `cargo clippy --locked --all-targets --all-features -- -D warnings`
  4. `cargo package --locked --allow-dirty` (leave pre-existing yanked `pin-project-lite v0.2.17` warning untouched)
  5. `node --check src/viewer/assets/review.js`
