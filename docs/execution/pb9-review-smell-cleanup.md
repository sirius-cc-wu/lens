---
type: "Execution Plan"
title: "PB-9 Mode A: Review Smell Cleanup"
description: "Ephemeral Layer 4 execution brief for behavior-preserving cleanup of the 5 diagnosed code smells in src/viewer/assets/review.js and src/review/routes.rs ahead of Slice 2."
status: "draft"
tags: [execution, refactoring, pb-9, code-smells, review-workbench]
generated: { by: "agent/thinker", at: "2026-12-27T21:42:00+08:00" }
---

# Execution Plan: PB-9 Mode A Review Smell Cleanup

## Governing Specs (Zero Behavior Change)
- Requirements: [`docs/requirements/review-workbench.md`](../requirements/review-workbench.md) (`R1`–`R9`)
- Architecture: [`docs/architecture/review-workbench.md`](../architecture/review-workbench.md) (`A1`–`A9`, updated to list `review-ui.js`)

## Strict Invariance Mandate
This is a **100% behavior-preserving** refactoring. Preserve every route, HTTP status code, JSON shape, error code/message, CSP/security header, `401` auth check, and DOM contract identically.

## Target Refactorings
1. **Extract `src/viewer/assets/review-ui.js` (`window.LensReviewUi`) from `src/viewer/assets/review.js`:**
   - Move pure formatting, PlantUML tab binding, source-line target highlighting, fragment scrolling, section/file button state calculation, `applyButtonState`, `sectionStatusesFromDom`, status/renamed/breakable-path helpers, sidebar group rendering, empty-state/header DOM builders, and banner DOM builders into `src/viewer/assets/review-ui.js`.
   - Embed and serve `GET /review-ui.js` in `src/review/routes.rs` (auth-protected by `review_auth_middleware` identically to `/review.js`, zero external CDNs).
   - Load `<script src="/review-ui.js?token={token}"></script>` right before `/review.js` in `src/review/page.rs`.
   - Keep `src/viewer/assets/review.js` well below 650 lines (controller/wiring shell only).
2. **Introduce `createViewState(shell)` in `src/viewer/assets/review.js`:**
   - Centralize `activeSnapshotId`, `activeHeadSha`, `activeBranch`, `base`, `branchFrozen`, `pendingBranch`, `activePath`, and `activeKind` so DOM `shell.dataset.*` stays synchronized from one owner (`commitSnapshot`, `setActiveFile`, `clearActiveFile`, `setBranchFrozen`, `isActiveMarkdown`, etc.).
3. **Flatten `reconcileFromHead` in `src/viewer/assets/review.js`:**
   - Extract `finishReconcile(data, refreshSections)` and `buildPendingUpdate(data, previous)` and simplify early returns with guard clauses.
4. **Add re-entrancy guard in `reloadContext()` (`src/viewer/assets/review.js`):**
   - Add `if (reloadInFlight) return;` at entry so rapid double-clicks on **Switch Review Context** cannot fire concurrent `POST /review/context/reload` requests.
5. **Refactor `mark_reviewed` in `src/review/routes.rs`:**
   - Replace `(updates, unmark_keys): (Vec<(String, String)>, Option<Vec<String>>)` with a local `enum ReviewedMutation { Mark(Vec<(String, String)>), Unmark(Option<Vec<String>>) }` dispatched once inside `update_record_locked`.
   - Extract `resolve_markdown_sections(...)` so `mark_reviewed` is flat and concise (<55 lines) with 100% identical status codes, error codes, and error messages.
6. **Asset auth test coverage (if route auth tests enumerate embedded assets):**
   - Include `/review-ui.js` in the `401` unauthenticated asset check and `200` JS content-type check.

## Builder Invariants
- Pure Production API (zero `#[cfg(test)]` hooks in `src/`).
- Zero Function-Body Comments (express intent via names, helpers, and docstrings).
- Zero Warnings (`-D warnings`).
- Behavior-named tests (`<condition_or_action>_then_<observable_result>`).
- Never modify `docs/verification/`, `docs/decisions/`, `docs/requirements/`, `docs/architecture/`, or `docs/execution/`.
- Stage ONLY modified/added functional code and test files via explicit paths (never `git add .` or `git add -A`).

## Required Verification Suite (Run Inside Worktree)
1. `cargo fmt --check`
2. `cargo test --locked`
3. `cargo clippy --locked --all-targets --all-features -- -D warnings`
4. `node --check src/viewer/assets/review-ui.js src/viewer/assets/review.js`
5. `npm run test:browser`
6. `cargo build --locked && node scripts/verify-lens.mjs prove-all && node scripts/verify-lens.mjs doctor`
