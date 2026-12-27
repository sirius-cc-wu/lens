---
type: "Qualification Verdict"
title: "Qualification Verdict: Published Comment Resolution and Export Filtering"
description: "Stage 5 Gate 2 and Gate 3 qualification verdict verifying published comment Resolve/Reopen, Show Resolved (N), active sidebar orphan filtering, --include-resolved export filtering, and review-export-modal.js extraction."
id: "QUAL-RESOLVE-REOPEN"
status: "verified"
tags: [verification, qualification, review-workbench, comments, export, gate2, gate3]
generated: { by: "agent/thinker", at: "2026-12-28T02:05:00+08:00" }
verified: { by: "process:gate2-goldfish", at: "2026-12-28" }
---

# Qualification Verdict: Published Comment Resolution and Export Filtering

- **Verdict:** **`VERIFIED`** (Unanimous Gate 2 R2: `code-review-and-quality` **`APPROVED`**, `spec-qualification` **`VERIFIED`**)
- **Branch / PR:** `feat/review-s2a-resolve-reopen` (PR #44)
- **Qualified Commits:** `8916cf0` (accepted architecture), `31fd351` (implementation), `7d9de04` (Gate 2 remediation & UI polish)
- **Governing Specifications:** [`REQ-REVIEW-WORKBENCH`](../requirements/review-workbench.md) (`R1`, `R4`, `R6`, `R7`, `R9.2`, `R9.3`, `OC-RW-4`, `OC-RW-5`), [`ARCH-REVIEW-WORKBENCH`](../architecture/review-workbench.md) (`A1`, `A2`, `A4`, `A7`, `A8`, `A11`), [`ADR-029`](../decisions/adr-029-review-workbench-boundaries.md) (`I1`–`I4`)

## 1. Rule & Invariant Traceability

| Requirement / Invariant | Implementation & Test Evidence | Status |
|---|---|---|
| `R1`, `ADR-029 I1` (Auth & security headers on new routes) | `POST /review/comments/:id/resolve` and `GET /review-export-modal.js` mounted behind `review_auth_middleware`; `HTTP 401` + security headers asserted in `src/review/routes_tests/files_and_views.rs` and `src/review/comments_tests/resolve_and_reopen.rs`. | Verified |
| `R6`, `A4`, `A7` (Type-anchored `resolved` lifecycle & legacy compatibility) | `CommentState::Published { snapshot_sha, resolved }` prevents resolved drafts at compile time; legacy records lacking `resolved` default to `false`; corrupted `("draft", resolved: true)` fails loudly with `TypeError::UnexpectedDraftResolved`; `ReviewRecord::set_comment_resolved` preserves immutable fields and returns idempotent `(comment, false)` when unchanged. | Verified |
| `R6` Ex 6.6 (Strict validation & illegal transitions) | `#[serde(deny_unknown_fields)]` on `CreateCommentRequest`, `UpdateCommentRequest`, and `ResolveCommentRequest` (`resolved: bool` required, no default) yields `HTTP 400` on missing/`null`/non-boolean/extra fields; `HTTP 409` on `draft` (`true`/`false`), `PATCH`/`DELETE` on resolved `published`, and writes while `branch_frozen`; `HTTP 404` on unknown/invalid `id`. | Verified |
| `R6` Ex 6.7 (`Show Resolved (N)`, orphan re-evaluation, sidebar count) | `resolving_active_comment_then_anchor_mutation_marks_orphaned_without_counting_until_reopened` verifies `orphaned` flips `false -> true` on snapshot apply while sidebar `orphaned_count` remains `0` until reopened (`1`); `tests/browser/review-resolve.spec.mjs` verifies collapsed `Show Resolved (N)` (including deleted sections/files), re-collapse after reopening the last resolved comment, cross-tab `state_synced` persistence, and disabled controls when branch-frozen. | Verified |
| `R7`, `A2`, `A7` (`--include-resolved` / `?include_resolved=` export) | `ExportComment.resolved` added to `schema_version: 1` JSON; drafts excluded under all flags; resolved excluded by default across UI, HTTP, and offline CLI; invalid `?include_resolved=` returns `HTTP 400`. | Verified |
| `A11` (`review-export-modal.js` & mutation resilience) | Export modal extracted into `src/viewer/assets/review-export-modal.js` (`window.LensReviewExportModal`) with `Include resolved` toggle and `reset()` wired into `resetDraftContext()`; `requestCommentMutation` catches network rejections cleanly across all 6 comment mutation callers; `matchingNewDraftEditors` deduplicates editor filtering. | Verified |

## 2. Verification Evidence

### Gate 2 Convergence (Two-Lane Goldfish)
- **Round 1 (`31fd351`):** `code-review-and-quality` **`Approve`** (non-blocking polish items); `spec-qualification` **`UNVERIFIED`** (missing tests for post-resolve orphan recomputation, `PATCH`/`DELETE` `409` on resolved published / `resolved: false` on draft, `401` on `/review-export-modal.js` and `/resolve`, plus absent Builder fatal-warning logs).
- **Round 2 (`31fd351..7d9de04`):** `code-review-and-quality` **`APPROVED`** (0 blocking defects; 1 non-blocking nit noting hidden `preview.textContent` clears on next `open()`); `spec-qualification` **`VERIFIED`** (all 5 Core Qualification Pillars `PASS`, 0 defects).

### Build, Test & Gate 3 Runtime Proof (`7d9de04`)
- `cargo fmt --check` — exit `0`
- `cargo clippy --locked --all-targets --all-features -- -D warnings` — exit `0`
- `RUSTFLAGS="-D warnings" cargo test --locked` — exit `0` (`395` lib + `9` bin + `17` CLI = `421` passed, `0` failed, `0` ignored)
- `npm run test:browser` — exit `0` (`69` passed, `0` failed, including `5` tests in `tests/browser/review-resolve.spec.mjs`)
- `node scripts/verify-lens.mjs prove-all && node scripts/verify-lens.mjs doctor` — exit `0` (verified default vs `--include-resolved` CLI/modal export, resolve/reopen, zero console/page/HTTP errors, clean repo)

## 3. Non-Blocking Follow-Ups
- `Nit`: Clearing `preview.textContent = ''` inside `LensReviewExportModal.reset()` avoids holding stale text in the hidden modal DOM between branch switches (already hidden and cleared synchronously on `open()`).
- Future extraction opportunity: Extract `src/review/types_tests.rs` from `src/review/types.rs` (`1,071L` total) and share a `tests/browser/review-fixture.mjs` helper when adding subsequent browser specs.
