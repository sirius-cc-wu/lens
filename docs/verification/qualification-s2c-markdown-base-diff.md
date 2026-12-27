---
type: "Qualification Verdict"
title: "Qualification Verdict: Shared Base-Comparison Backend and Markdown Diff UI"
description: "Stage 5 Gate 2 and Gate 3 qualification verdict verifying GitPort::read_base_text, pure src/review/diff.rs, MarkdownSection.byte_range, WorktreeFingerprint.merge_base, SnapshotCache.base_comparisons, and R10 Markdown Changed-vs-base UI."
id: "QUAL-MARKDOWN-BASE-DIFF"
status: "verified"
tags: [verification, qualification, review-workbench, diff, markdown, gate2, gate3]
generated: { by: "agent/thinker", at: "2026-12-28T04:25:00+08:00" }
verified: { by: "process:gate2-goldfish", at: "2026-12-28" }
---

# Qualification Verdict: Shared Base-Comparison Backend and Markdown Diff UI

- **Verdict:** **`VERIFIED`** (Unanimous Gate 2 R2: `code-review-and-quality` **`APPROVE`**, `spec-qualification` **`VERIFIED`**)
- **Branch:** `feat/review-s2c-markdown-base-diff`
- **Qualified Commits:** `7b6dd06` (initial implementation), `074c994` (R2 remediation & `git_tests.rs` extraction)
- **Governing Artifacts:** [`REQ-REVIEW-CHANGE-DIFF`](../requirements/review-workbench/change-diff.md) (`R10`, `Ex 10.1`–`Ex 10.6`, `OC-RW-6`), [`REQ-REVIEW-WORKBENCH`](../requirements/review-workbench.md) (`R3`, `R4`, `R5`, `R6`, `R9`), [`REQ-REVIEW-MOBILE-VIEWING`](../requirements/review-workbench/mobile-viewing.md) (`R12`), [`ARCH-REVIEW-WORKBENCH`](../architecture/review-workbench.md) (`A1`, `A3`, `A5`, `A6`, `A8`, `A10`, `A11`), [`ADR-029`](../decisions/adr-029-review-workbench-boundaries.md)

## 1. Rule & Invariant Traceability

| Requirement / Invariant | Verification Evidence | Status |
|---|---|---|
| `A3` (`GitPort::read_base_text`, literal pathspecs, `040000` tree → `Absent`, bounded read) | Shell-free `GitCliAdapter::read_base_text` uses `--literal-pathspecs`, `ls-tree -z`, `cat-file -s`, and bounded `cat-file blob` (`AsyncReadExt::take(max_bytes + 1)` with clean reaping and capped stderr); verified across regular, absent, `040000` tree, `120000` symlink, oversized, binary, `:(top)`, and `:!` in `src/review/git_tests.rs`. | Verified |
| `A5`, `A6` (`MarkdownSection.byte_range`, `merge_base` cache & watcher invalidation) | Full-document `byte_range: Range<usize>` recorded on `MarkdownSection`; `SnapshotCache.base_comparisons` accounted against `MAX_SNAPSHOT_BYTES` with cross-branch rejection (`snapshot.rs`); `WorktreeFingerprint.merge_base` wired through `build_review_snapshot`/`build_fingerprint_from_snapshot`/`compute_fingerprint` (`watch.rs`). | Verified |
| `A8`, `OC-RW-6` (Wire schema, `\u003c`/`\u003e` script escaping, 5-step precedence, `FreshUnavailable`) | `FileViewResponse.base_comparison` + `<script type="application/json" id="review-base-comparison">` with `<` → `\u003c` and `>` → `\u003e`; exact `401` → `404` → `409` → `404` → `200` precedence; `PendingBaseInput::FreshUnavailable` avoids caching transient `GitError` (verified via retry test); `/review-diff.js` authenticated (`HTTP 401`). | Verified |
| `R10`, `A10` (`src/review/diff.rs` pure Myers/LCS engine) | Pure zero-dep Rust Myers/LCS unified-hunk builder (`CONTEXT_LINES = 3`, `MAX_MYERS_EDIT_DISTANCE = 2048` fallback); `BaseComparison::{Markdown, Unavailable}` (`Source` deferred cleanly); whitespace-only equal-hash stays `unchanged`. | Verified |
| `R10` `Ex 10.1`–`Ex 10.6` (`review-diff.js` + `review-preservation.js`) | `tests/browser/review-diff.spec.mjs` verifies full-contrast `unchanged`, sticky `Next Changed` wrapping & heading clearance below `#review-sticky-top`, `Changed Only` toggle-off preservation + `Apply & Stay Here` anchor preservation (`isVisibleSection`), renamed `old_path`, added spec, removed-only (`0/3 rev` + `Removed sections from base (1)`), distinct `Updated` vs `Changed vs base`, zero-diff control omission, binary/oversized/symlink `Base diff unavailable` fallback, and per-section `Diff` keeping `Mark Reviewed`/`Add Comment` usable. | Verified |

## 2. Gate 2 Convergence
- **Round 1 (`7b6dd06`):** `code-review-and-quality` `Changes Requested` (`Changed Only` anchor capture bug, `PendingBaseInput::Cached` `GitError` conflation, unused JS exports, test naming, `git.rs > 1,000L`); `spec-qualification` `UNVERIFIED` (phantom JS exports/`revealStickyHeader`, weak browser assertions, direct private-struct seeding in `watch.rs`, missing `deleted`/cross-branch assertions).
- **Round 2 (`074c994`):** Unanimous — `code-review-and-quality` **`APPROVE`** (0 blocking defects; 3 minor optional nits), `spec-qualification` **`VERIFIED`** (all 5 pillars `PASS`, 0 defects).

## 3. Build, Test & Gate 3 Evidence (`074c994`)
- `cargo fmt --check` — exit `0`
- `cargo clippy --locked --all-targets --all-features -- -D warnings` — exit `0`
- `RUSTFLAGS="-D warnings" cargo test --locked` — exit `0` (`407` lib + `9` bin + `17` CLI = `433` passed, `0` failed)
- `npm run test:browser` — exit `0` (`83` passed)
- `node scripts/verify-lens.mjs prove-all && node scripts/verify-lens.mjs doctor` — exit `0`

## 4. Non-Blocking Follow-Ups (Fold into `S2d`)
- Remove `decorateHeader` from `window.LensReviewDiff` export object and rename/inline single-line `ensureSectionBody` in `review-diff.js`.
- Add a `.modified(...)` oversized/binary `.md` case to `deleted_oversized_and_binary_views_then_return_notice_json` in `src/review/routes_tests/files_and_views.rs`.
