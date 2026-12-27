---
type: "Execution Plan"
title: "Toggleable Mark Reviewed / Mark Unreviewed"
description: "Ephemeral Layer 4 Builder execution brief implementing undoable/toggleable section and file reviewed controls per REQ-REVIEW-WORKBENCH R5/OC-RW-3 and ARCH-REVIEW-WORKBENCH A8."
status: "draft"
tags: [execution, review-workbench, sections]
generated: { by: "agent/thinker", at: "2026-12-27T20:58:00+08:00" }
---

# Execution Plan: Toggleable `Mark Reviewed` / `Mark Unreviewed`

## Governing Specs (Do Not Duplicate Prose)
- Requirements: [`docs/requirements/review-workbench.md`](../requirements/review-workbench.md) (`R5`, `Ex 5.4`, `Ex 5.5`, `OC-RW-3`, `R9.2`, `R9.3`)
- Architecture: [`docs/architecture/review-workbench.md`](../architecture/review-workbench.md) (`A8`, Section 4 Failure Modes)

## Target Files & Symbols
1. **`src/review/types.rs`** (`ReviewRecord`):
   - Update `mark_sections_reviewed` to return `bool` (`changed`): skip `.or_default()` on empty `updates` and return `true` only when a key is newly inserted or its hash changes.
   - Add `unmark_sections_reviewed(&mut self, path: &str, keys: Option<&[String]>, head_order: Option<Vec<SectionKey>>) -> bool` (or remove matching key(s); when `keys` is `None`, clear all stored keys for `path`; prune empty per-file map from `self.sections`; retain `self.section_orders`; return `true` only if at least one key was removed).
2. **`src/review/routes.rs`** (`MarkReviewedRequest`, `mark_reviewed`):
   - Add `#[serde(default = "default_reviewed")] reviewed: bool` (returning `true`) — **never** `Option<bool>`, so explicit `reviewed: null` fails deserialization with `HTTP 400`.
   - Keep full validation parity for both `reviewed: true` and `reviewed: false` (`path`, `snapshot_id`, `branch_frozen`, Markdown text eligibility, `scope` / unknown section key).
   - Return `should_persist = changed` from `update_record_locked` so idempotent `HTTP 200` calls (already `Reviewed` with same hash on `true`, or already `Unreviewed` / zero-section Markdown file on `false`) skip disk writes and `ReviewEvent::StateSynced` broadcasts while preserving rollback-on-save-failure.
3. **`src/review/page.rs`** (`build_shell_body_parts`):
   - Render accurate initial `aria-pressed`, disabled state, and label (`Mark File Reviewed` vs `Mark File Unreviewed`) on preloaded Markdown views, or guarantee `review.js` `init()` synchronizes immediately from rendered sections and `branchFrozen` (prefer accurate attributes in `page.rs` **plus** `review.js` sync so non-JS / initial paint matches `R5`).
4. **`src/viewer/assets/review.js`** (`syncControlStates`, `decorateSections`, `applySectionStatuses`, `bindHeaderActions`, `updateHeader`, `markReviewed`, `applyLatestUpdate`, `navigateToUrl`, SSE handlers):
   - Compute file toggle button label, `aria-pressed`, disabled state, and outgoing `reviewed` flag from current `sections` (and `data.sections` inside `updateHeader`, **never** stale `docRoot` DOM before `docRoot.innerHTML = data.html`).
   - Toggle section buttons between `Mark Reviewed` (`aria-pressed="false"`, `reviewed: true`) and `Mark Unreviewed` (`aria-pressed="true"`, `reviewed: false`), disabled on all states when `branchFrozen`.
   - Toggle file button to `Mark File Unreviewed` (`aria-pressed="true"`, `reviewed: false`) when `sections.length > 0` and all sections are `reviewed`; otherwise `Mark File Reviewed` (`aria-pressed="false"`, `reviewed: true`, disabled when `branchFrozen` or `sections.length === 0`).
   - Re-synchronize across all transitions: initial render, toggle click response, `Apply & Stay Here`, `navigateToUrl` / `popstate`, and SSE `state_synced`, `branch_changed`, `resync` / reconnect.
5. **Tests:**
   - `src/review/test_support.rs`: optional helper for `reviewed: false` / raw JSON requests.
   - `src/review/routes_tests/sections_and_events.rs`: extend route matrix for omitted `reviewed` default (`true`), `reviewed: false` (section & file), `Updated -> Unreviewed`, zero-section Markdown file (`true` & `false`), idempotent `HTTP 200` with zero `state_synced` event emission, `reviewed: null` / `"yes"` / `1` returning `HTTP 400`, `reviewed: false` validation parity (`400`/`404`/`409`), `section_orders` retention, empty-map pruning, and save-failure rollback on unmark.
   - `src/review/types.rs` unit tests: `mark_sections_reviewed` / `unmark_sections_reviewed` `changed` return value, empty-map pruning, `section_orders` retention.
   - `tests/browser/review.spec.mjs`: section unmark (`Mark Reviewed` ↔ `Mark Unreviewed` + `aria-pressed`), reload persistence, file toggle (`Mark File Reviewed` ↔ `Mark File Unreviewed`), `Updated` → `Unreviewed`, `Apply & Stay Here` file-button sync, `navigateToUrl` sync, and `branch_frozen` disabling all toggle states.

## Builder Invariants
- **Pure Production API:** Zero `#[cfg(test)]` hooks or test-mode branches in `src/`.
- **Zero Function-Body Comments:** Express intent via names, helpers, and docstrings (`///`). Restrict body comments strictly to mandatory tool/safety directives.
- **Zero Warnings:** Pass `RUSTFLAGS="-D warnings"` / `clippy -- -D warnings`.
- **Behavior-Named Tests:** `<condition_or_action>_then_<observable_result>`.
- **Isolation & Explicit Staging:** Never modify or stage `docs/verification/` or `docs/decisions/`. Stage only modified functional code and test files via explicit paths (never `git add .` or `git add -A`).

## Required Verification Suite (Run Inside Worktree)
1. `cargo fmt --check`
2. `cargo test --locked`
3. `cargo clippy --locked --all-targets --all-features -- -D warnings`
4. `node --check src/viewer/assets/review.js`
5. `npm run test:browser`
6. `cargo build --locked && node scripts/verify-lens.mjs prove-all && node scripts/verify-lens.mjs doctor`
