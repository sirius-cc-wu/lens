---
type: "Qualification Verdict"
title: "Qualification Verdict: Non-Markdown Single-Column Diff and Standalone PlantUML Source Mode"
description: "Stage 5 Gate 2 and Gate 3 qualification verdict verifying BaseComparison::Source, single-column Diff / Full File toggling, standalone .puml Source diffs, read-only removed lines, dynamic comment colSpan, deep-link auto-switching, and R4 preservation across Apply & Stay Here."
id: "QUAL-SOURCE-SINGLE-COLUMN-DIFF"
status: "verified"
tags: [verification, qualification, review-workbench, diff, source, plantuml, gate2, gate3]
generated: { by: "agent/thinker", at: "2026-12-28T05:00:00+08:00" }
verified: { by: "process:gate2-goldfish", at: "2026-12-28" }
---

# Qualification Verdict: Non-Markdown Single-Column Diff and Standalone PlantUML Source Mode

- **Verdict:** **`VERIFIED`** (Unanimous Gate 2 R2: `code-review-and-quality` **`APPROVE`**, `spec-qualification` **`VERIFIED`** carried forward from R1 per Option 3B)
- **Branch:** `feat/review-s2d-source-single-column-diff`
- **Qualified Commits:** `1fd84da` (initial implementation), `0744d47` (R2 remediation)
- **Governing Artifacts:** [`REQ-REVIEW-CHANGE-DIFF`](../requirements/review-workbench/change-diff.md) (`R11`, `Ex 11.1`–`Ex 11.6`, `OC-RW-6`), [`REQ-REVIEW-WORKBENCH`](../requirements/review-workbench.md) (`R3`, `R4`, `R6`, `R7`), [`REQ-REVIEW-MOBILE-VIEWING`](../requirements/review-workbench/mobile-viewing.md) (`R12`), [`ARCH-REVIEW-WORKBENCH`](../architecture/review-workbench.md) (`A1`, `A3`, `A5`, `A8`, `A10`, `A11`), [`ADR-029`](../decisions/adr-029-review-workbench-boundaries.md)

## 1. Rule & Invariant Traceability

| Requirement / Invariant | Verification Evidence | Status |
|---|---|---|
| `R11` / `Ex 11.1`, `A10` (`BaseComparison::Source` & single-column `Diff` / `Full File`) | Added `BaseComparison::Source { has_changes, hunks, changed_new_lines }` with `estimated_bytes()` accounting, `compare_source_with_base`, `unchanged_source_comparison`, and `collect_changed_new_lines` in `src/review/diff.rs`. Exhaustive match in `src/review/views.rs` resolves base comparisons for all `CachedFileEntry::Text` files without caching transient `FreshUnavailable(GitError)`. `review-diff.js` renders strictly 3-column single-column `Diff` by default on `modified`/`renamed`, `Full File` default with toggle on `added`, changed-line gutter indicators in `Full File`, and detaches inactive tables so `#L<n>` IDs never duplicate. | Verified |
| `R3`, `R11` (Non-Markdown `Specs & Docs` & standalone `.puml` `Source` mode) | Verified for `.json` and standalone `.puml` in `src/review/routes_tests/files_and_views.rs` and `tests/browser/review-source-diff.spec.mjs`. Standalone `.puml` hides the `Diff`/`Full File` toggle on `Diagram`, reveals it on `Source`, and syncs tab changes via `syncPlantUmlTab`. | Verified |
| `R6`, `R7`, `R11` / `Ex 11.2` (Read-only removed lines, dynamic `colSpan`, draft survival) | `appendUnifiedHunkRows` omits `id`, `data-commentable-line`, and `<a>` anchors on `removed` (`-`) rows. `review-comments.js` binds and renders strictly against `tr[data-commentable-line]` with dynamic `td.colSpan` (`3` in `Diff`, `2` in `Full File`). Unsaved drafts and active comments survive toggles. | Verified |
| `R4`, `R11`, `R12` / `Ex 11.3` (Deep-link auto-switch, sticky clearance & `Apply & Stay Here` preservation) | `diffLineSet` (`Set<number>`) provides O(1) out-of-hunk checks in `revealFragmentTarget`, auto-switching to `Full File` (and `.puml` `Source`). `review-ui.js` `highlightSourceTarget` clamps ranges to max line number instead of `rows.length`. `preferredSourceMode` preserves `Full File` and out-of-hunk unsaved drafts across `Apply & Stay Here`; `clearTargetedRows` prevents stale highlights on detached tables. | Verified |
| `R11` / `Ex 11.4`–`Ex 11.6`, `OC-RW-6` (Fallback & status precedence) | Working-tree `deleted`/`oversized`/`binary` (including modified `.md`) return `R3` notices with zero `GitPort::read_base_text` calls. Unavailable base entries (`binary`, `oversized`, `non_regular`, `git_error`) degrade to `Full File` + non-blocking `Base diff unavailable` notice (transient `git_error` retries cleanly). Unchanged linked source, zero-textual-change `git mv`, and mode-only `chmod +x` open in `Full File` with no toggle. Exact `401` → `404` → `409` precedence verified. | Verified |
| `R11`, `R12` (Narrow viewport & CSP/hygiene) | `390x844` renders single-column `Diff` with zero document-level horizontal overflow (`scrollWidth <= innerWidth`). Zero `innerHTML` sinks in `review-{diff,ui,comments}.js`, zero function-body comments, zero `#[allow(dead_code)]`, zero `#[cfg(test)]` hooks in production `src/`. | Verified |

## 2. Gate 2 Convergence
- **Round 1 (`1fd84da`):** `spec-qualification` **`VERIFIED`** (all 5 pillars `PASS`, 0 defects); `code-review-and-quality` `Changes Requested` (3 required findings: `Apply & Stay Here` resetting `Full File` to `Diff`, O(N²) DOM scan in `revealFragmentTarget` & redundant loop in `markChangedFullRows`, dead `_ => None` arm in `views.rs`; plus 2 optional cleanups).
- **Round 2 (`0744d47`):** `code-review-and-quality` **`APPROVE`** (0 blocking defects; all R1 findings and both cleanups resolved, 2 regression tests added); `spec-qualification` R1 **`VERIFIED`** carried forward per Option 3B.

## 3. Build, Test & Gate 3 Evidence (`0744d47`)
- `cargo fmt --check` — exit `0`
- `cargo clippy --locked --all-targets --all-features -- -D warnings` — exit `0`
- `RUSTFLAGS="-D warnings" cargo test --locked` — exit `0` (`415` lib + `9` bin + `17` CLI = `441` passed, `0` failed, `0` ignored)
- `npm run test:browser` — exit `0` (`91` passed)
- `node scripts/verify-lens.mjs prove-all && node scripts/verify-lens.mjs doctor` — exit `0` (`doctor`, `viewer-document`, `review-workbench`, `review-live-updates`, `review-comments-export` all passed)

## 4. Non-Blocking Notes
- All three non-blocking follow-ups carried forward from `QUAL-MARKDOWN-BASE-DIFF` (`decorateHeader` export removal, `ensureSectionBody` inline, modified oversized/binary `.md` route test) were folded into this PR and verified complete.
