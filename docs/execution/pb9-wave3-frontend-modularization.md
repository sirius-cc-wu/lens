---
type: "Execution Plan"
title: "PB-9 Wave 3: Frontend Modularization, Shared Viewer Assets & Comment Coupling Cleanup"
description: "Behavior-preserving Wave 3 refactoring brief extracting shared viewer-media.js and document-content.css, decomposing review.js into review-preservation.js and review-sse.js, fixing the applyLatestUpdate refreshComments race, cleaning up review-comments.js, and hardening the stop-to-reopen browser test race."
id: "EXEC-PB9-REVIEW-WAVE3"
status: "draft"
tags: [execution, refactoring, pb-9, frontend, review-workbench]
generated: { by: "agent/thinker", at: "2026-12-26T13:36:00+08:00" }
---

# PB-9 Wave 3: Frontend Modularization & Shared Viewer Assets

Governing specs (read-only — do **not** modify `docs/`):
- [REQ-REVIEW-WORKBENCH](../requirements/review-workbench.md) (`R1`–`R9`, `OC-RW-1`–`OC-RW-5`)
- [ARCH-REVIEW-WORKBENCH](../architecture/review-workbench.md) (`A1`, `A8`, Section 1 Target Module Layout)

Strict invariance mandate: **zero behavior drift** across both the standard `lens` viewer and `lens review` workbench (except fixing the un-awaited `applyLatestUpdate` comment-refresh race and hardening the flaky stop-to-reopen retry in `tests/browser/review.spec.mjs`).

## Tasks

### 1. Extract Shared Viewer/Review Media & Stylesheet
- Create `src/viewer/assets/viewer-media.js` exposing `window.LensViewerMedia`:
  - Single-source PlantUML error/retry binding, KaTeX rendering (`KATEX_BASE_OPTIONS` preserving `trust: false`, `maxExpand: 1000`), strict-mode Mermaid initialization, and SVG Blob URL export/revocation.
  - Flatten deep nesting (`renderMermaidContainer`, `attachMermaidBlobLink`, `revealMermaidFailure`, `revealMathBlockFailure`).
  - Keep `src/viewer/assets/app.js` and `src/viewer/assets/review.js` delegating through `window.LensViewerMedia` with identical behavior.
- Create `src/viewer/assets/document-content.css` containing the ~44 shared `.source-*`, `.markdown-table`, `.diagram`, `.math-*`, `.document-metadata`, and `.frontmatter-error` rules deduplicated from `app.css` and `review.css`.
- Export `viewer_media_script()` and `document_content_stylesheet()` from `src/viewer/page.rs` and re-export from `src/viewer/mod.rs`.
- Serve `/viewer-media.js` and `/document-content.css` from both `src/viewer/routes.rs` and `src/review/routes.rs`.
- Load `/document-content.css` before `/app.css` (or `/review.css`) and `/viewer-media.js` after `/mermaid.js` and before `/app.js` (or review scripts) in:
  - `src/viewer/page.rs`: both `page()` and `source_page()` (`L205, L214`) — update existing asset-order assertions in `src/viewer/page.rs` (`L294-298`, `L352-354`, `L486-511`) and `src/viewer/routes.rs` (`L352-354`) if needed.
  - `src/review/page.rs`: load `katex.js` → `mermaid.js` → `viewer-media.js` → `review-preservation.js` → `review-sse.js` → `review-comments.js` → `review.js`.
- Note: `tests/browser/lens.spec.mjs` (`L775, L880`) intercepts/fetches `/app.js`; ensure those 55 tests keep passing unchanged.

### 2. Decompose `review.js` & Clean Up `review-comments.js`
- Create `src/viewer/assets/review-preservation.js` (exposing a clean namespace, e.g., `window.LensReviewPreservation`):
  - DOM capture/restore for scroll offset, active heading/`#L` anchor, open `<details>`, and **single-source** `[data-draft-key]` textarea focus/selection capture & restore.
  - Shared `parseSectionKey` (with `Array.isArray(parsed[0])` guard) and `readErrorMessage`.
- Create `src/viewer/assets/review-sse.js` (exposing e.g., `window.LensReviewSse`):
  - `EventSource` lifecycle with `500ms` → `10s` exponential backoff, reconnect resync callback, and event dispatch (`worktree_updated`, `branch_changed`, `state_synced`, `resync`).
- Serve `/review-preservation.js` and `/review-sse.js` in `src/review/routes.rs`.
- Refactor `src/viewer/assets/review.js` (~1,415 LOC → ~450–550 LOC):
  - Delegate media/math/Mermaid to `window.LensViewerMedia`, preservation/`parseSectionKey`/`readErrorMessage` to `window.LensReviewPreservation`, and SSE to `window.LensReviewSse`.
  - Extract `refreshCommentsSafe()` (collapsing 8 duplicate `if (commentsUI)` catch blocks).
  - Extract `commitActiveSnapshot()` (collapsing 3 duplicate snapshot-commit blocks in `applyLatestUpdate`).
  - Convert `reconcileFromHead` to flat `async function` with guard clauses.
  - **Fix race:** `await refreshCommentsSafe()` inside `applyLatestUpdate` **before** calling `restorePreservationState(saved)`.
  - Pass explicit container refs (`docRoot`, `sidebarHeader`, etc.) into `window.LensReviewComments.attach(...)`.
- Refactor `src/viewer/assets/review-comments.js`:
  - Use explicit container refs from `attach(...)` instead of global `document.getElementById('review-document')` / `.review-sidebar-header` lookups.
  - Reuse shared draft preservation, `parseSectionKey`, and `readErrorMessage` from `window.LensReviewPreservation`.
  - Delete dead `entry.selectionStart`/`entry.selectionEnd` writes in `syncDraftFieldSnapshot` and unwrap the single-argument `Object.assign({ ... })` no-op in `buildEditorForm`.
  - Extract focused helpers: `renderFileComments`, `renderSectionComments`, `renderLineComments`, `renderOrphanedComments`, `buildCommentMeta`, `buildDraftActions`, `ensureExportModal`, `openNewDraftEditor`, `requestCommentMutation`.
  - Avoid redundant manual `bridge.loadSidebar()` only if SSE `state_synced` is guaranteed in unit/E2E flow; otherwise keep behavior identical and document why briefly in commit message.

### 3. Harden `tests/browser/review.spec.mjs` Stop-to-Reopen Race
- In `tests/browser/review.spec.mjs`, `stopService()` followed immediately by `openReview()` (around `L185-186`) can hit `"Lens background service is stopping"` from `src/service/server.rs:318` while the old daemon drains SSE.
- Update `openReview` (or a small helper in `review.spec.mjs`) with a bounded retry loop (e.g., up to 20 attempts with short 100ms delay) **only** when `result.status !== 0` and `result.stderr` includes `"Lens background service is stopping"`; fail immediately on any other error.

## Constraints & Hygiene
- **Zero edits to `docs/`**. Stage only explicit `src/` and `tests/` paths (never `git add .`, `git add -A`, or wildcards).
- **Zero function-body comments** in both Rust and JS (only mandatory `// SAFETY:` or file-level provenance headers).
- **Pure Production API**: zero `#[cfg(test)]` hooks, zero `#[allow(dead_code)]`, zero `#[allow(clippy::too_many_arguments)]`.
- Keep all names enduring domain names (zero `wave3`/`slice`/`task` identifiers in code or tests).

## Mandatory Verification (Run Before Commit)
1. `cargo fmt --check`
2. `cargo test --locked`
3. `cargo clippy --locked --all-targets --all-features -- -D warnings`
4. `cargo package --locked --allow-dirty`
5. `node --check src/viewer/assets/app.js src/viewer/assets/viewer-media.js src/viewer/assets/review-preservation.js src/viewer/assets/review-sse.js src/viewer/assets/review-comments.js src/viewer/assets/review.js`
6. `npm run test:browser` (**all 59 Playwright tests**: 55 `lens.spec.mjs` + 4 `review.spec.mjs`, 0 failed)
7. Record exact command results, line counts of `src/viewer/assets/*.{js,css}`, and `git status --porcelain` in commit message + final stdout report.
