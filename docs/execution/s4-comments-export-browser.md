---
type: "Execution Plan"
title: "Slice 4 Execution Brief: Anchored Comments, UI/CLI Export & Browser Suite"
description: "Ephemeral zero-HIL execution brief for terminal Slice 4 of lens review: anchored comments CRUD and publish lifecycle, orphaned recomputation, deterministic HTTP and offline CLI export, review-comments.js UI, full Slice 4 scaffolding removal, and Playwright E2E suite."
id: "EXEC-REVIEW-WORKBENCH-S4"
status: "accepted"
tags: [execution, review-workbench, slice-4]
generated: { by: "agent/thinker", at: "2026-12-26T06:20:00+08:00" }
---

# Slice 4 Execution Brief: Anchored Comments, UI/CLI Export & Browser Suite

Governing specs (link-only; do not duplicate rules):
- Requirements: [REQ-REVIEW-WORKBENCH](../requirements/review-workbench.md) (`R6`, `R7`, `R8`, `R9.1`, `R9.3`, `R9.4`, `OC-RW-4`, `OC-RW-5`)
- Architecture: [ARCH-REVIEW-WORKBENCH](../architecture/review-workbench.md) (`A1`, `A2`, `A4`, `A5`, `A6`, `A7`, `A8`)
- Glossary: [glossary.md](../glossary.md)
- Accepted ADRs: [ADR-002](../decisions/adr-002-loopback-viewer-scope.md), [ADR-017](../decisions/adr-017-session-plantuml-server.md), [ADR-022](../decisions/adr-022-per-user-background-service.md), [ADR-024](../decisions/adr-024-background-service-stop-command.md), [ADR-025](../decisions/adr-025-in-browser-source-code-rendering.md), [ADR-027](../decisions/adr-027-native-parser-math-pulldown-cmark-013.md), [ADR-028](../decisions/adr-028-unix-only-platform-scope.md)
- Prior verdict (non-blocking notes): [QUAL-REVIEW-WORKBENCH-S3](../verification/qualification-review-workbench-s3.md)

## Objective

Complete the terminal slice of `lens review`: anchored comments (`draft` → `published` lifecycle, `orphaned` recomputation), deterministic HTTP & offline CLI export (`lens review export`), embedded `review-comments.js` UI (keeping `routes.rs` thin and `review.js` modular), removal of **all** remaining Slice 4 `#[allow(dead_code)]` scaffolding annotations, and Playwright end-to-end coverage in `tests/browser/review.spec.mjs`.

## Exact File & Wiring Scope

1. **CLI Grammar & Offline Entry Point (`src/main.rs`, `src/lib.rs`, `src/review/git.rs`)**
   - Add nested `ReviewCommand::Export { path: Option<PathBuf>, #[arg(long, conflicts_with = "markdown")] json: bool, #[arg(long, conflicts_with = "json")] markdown: bool }` under `Command::Review` in `src/main.rs`.
   - Enforce **Watchpoints #8c, #14** & `R7 Ex 7.2, 7.5`: `lens review ./export` targets literal path `./export`; reject `lens review --base main export`, `lens review path export`, `lens --scope target review export`, `lens review export --json --markdown`, and unknown flags (`--yaml`) exiting non-zero on `stderr` with empty `stdout`.
   - Expose `#[doc(hidden)] pub async fn review_export(path: Option<PathBuf>, format: ReviewExportFormat) -> anyhow::Result<()>` in `src/lib.rs` running 100% offline with zero IPC and zero daemon startup.
   - Add `GitPort::inspect_worktree_identity` (implemented in `GitCliAdapter`) resolving `(WorktreeRoot, git_common_dir, BranchKey, tracked_paths, visible_untracked_paths)` without requiring `--base` or `merge-base`, rejecting missing/unreadable paths, non-worktree dirs, and bare repos cleanly.
   - Add CLI unit tests (`src/main.rs`) and offline CLI integration tests (`tests/cli.rs`) covering `lens review export`, `--json`, `--markdown`, `--json --markdown` failure (empty `stdout`), `--yaml` failure, non-worktree/corrupt state failure (empty `stdout`), `lens review ./export`, and zero repo writes (`R7`, `R8`).

2. **Anchored Comments & Lifecycle (`src/review/comments.rs` — new)**
   - Keep `routes.rs` thin by placing comment domain logic, hashing/snippets, orphan recomputation, and HTTP handlers in `src/review/comments.rs` (wired into `routes::router`):
     - `GET /review/comments`: list all `ReviewComment[]` with current `orphaned` flags.
     - `POST /review/comments`: `{ anchor, severity, body, snapshot_id }` → `HTTP 201 ReviewComment` (`draft`).
     - `PATCH /review/comments/:id`: `{ body?, severity? }` → `HTTP 200 ReviewComment` (`draft` only; `409` on `published`; `404` on unknown `:id`; `400` on empty update or blank body).
     - `DELETE /review/comments/:id`: `draft` only → `HTTP 200 { "deleted": id }` (`409` on `published`; `404` on unknown `:id`).
     - `POST /review/comments/:id/publish`: `{ snapshot_id }` → `HTTP 200 ReviewComment` (idempotent on already-`published` preserving original `snapshot_sha` & `snippet`; captures `snapshot.head_sha` from requested `snapshot_id` on `draft` → `published`).
     - `POST /review/comments/publish-all`: `{ snapshot_id }` → `HTTP 200 { published: Vec<ReviewComment> }` (transitions all `draft` comments using requested `snapshot_id`, leaves already-`published` untouched).
   - Map all `JsonRejection` errors to `HTTP 400` (never Axum's default `422`).
   - Enforce `R6`, `A4`, `A5`, and `ARCH §4`: `branch_frozen` → `409 branch_changed`; unknown/evicted/cross-branch `snapshot_id` → `409 snapshot_mismatch`; unauthorized path or unknown `:id` → `404`; non-head uncached unchanged linked file → `409`; anchor kind × file type pairings (`section` on Markdown `Text` only; `lines` on non-Markdown UTF-8 `Text` only incl. `.puml` per **Watchpoint #11**; `file` on non-Markdown regular non-deleted/non-oversized/non-binary files on creation) with `400` on mismatches, blank body, invalid severity, unknown section key, `start_line == 0`, `start > end`, `end > line_count`, or `0`-byte file.
   - Baseline hashes & snippets (**Watchpoint #13**): `section` uses `R5` normalized SHA-256 + UTF-8 char-boundary-safe snippet truncated to `MAX_SNIPPET_CHARS` (`240`); `lines` hashes `CRLF -> LF` normalized `start_line..=end_line` (untrimmed) with normalized lines as `snippet` (line count splits on `\n` after `CRLF -> LF`, excluding trailing newline); `file` stores `anchor_hash: None`, `snippet: None`.
   - Persist via `store.save` under `record_lock` with rollback on error, broadcasting `ReviewEvent::StateSynced`.
   - Shared `recompute_orphaned_comments_for_snapshot` called in `watch.rs` on snapshot commit, on session startup, and on `context_reload` (persisting whenever `orphaned` flags or `section_orders` change). `file` comments orphan only on deletion or unreadable/unauthorized file; `section`/`lines` orphan on deletion, unreadable/unauthorized, binary/oversized, or `anchor_hash` mismatch.
   - Wire `clock: Arc<dyn ClockPort>` into `ReviewAppState` and `start_review_session_with` so `create_comment` uses `clock.now_rfc3339()` and `CommentId::generate()`.
   - **Terminal scaffolding cleanup:** Remove **all** remaining `12` `#[allow(dead_code)]` annotations in `src/review/mod.rs` (4) and `src/review/types.rs` (8) so `grep -rn "allow(dead_code)" src/review/` returns zero matches.

3. **Deterministic Export (`src/review/export.rs` — new)**
   - Shared pure sorting & rendering for both `GET /review/export?format=json|markdown` (`400` on invalid `format`, default `markdown`) and offline `review::export_review`.
   - Strictly `CommentState::Published { .. }` (never `Draft`).
   - Exact order (`R7`, `Ex 7.1`): `severity` (`Blocker` → `Question` → `Nit`), `path` (lexicographical), same-file anchor position (active `section` in document order → active `lines` by `(start_line, end_line)` → active `file` → `orphaned` by original anchor key/line), `created_at`, `id` (lexicographical).
   - Exact `R7` JSON schema (`schema_version: 1`): top-level `"path"` on each comment object, `"anchor"` without `"path"` (`{"kind":"section","heading_path":[...],"occurrence":0}`, `{"kind":"lines","start_line":N,"end_line":M}`, `{"kind":"file"}`). Empty export: `comments: []` or `No published review comments.\n`, exit `0`.
   - Offline `export_review` loads via `AtomicJsonReviewStore::load` without writing to disk; evaluates `orphaned` and Markdown document order from working tree when present and readable (missing/disallowed file → `orphaned: true`; permission/read error on existing file → retains persisted `comment.orphaned` and exits `0`).
   - Unit tests in `comments.rs` and `export.rs` covering `R6 Ex 6.1–6.6`, `R7 Ex 7.1–7.6`, `R9.1 Ex 9.1`, `R9.3 Ex 9.4` (concurrent LWW `edit`, idempotent `publish`+`publish`, `409` on edit/delete of already-published draft).

4. **Frontend Comments & Export UI (`src/viewer/assets/review-comments.js` — new, plus minimal hooks in `review.{js,css}` & `src/review/page.rs`)**
   - Embedded `src/viewer/assets/review-comments.js` served at `GET /review-comments.js` (token-protected, loaded before `review.js`, zero external CDNs).
   - Fold in `QUAL-REVIEW-WORKBENCH-S3` cleanups in `review.js`: extract `resetContextToSnapshot(data, clearActiveView)` (also updating `base`/`shell.dataset.base`) and `syncBranchFreezeState(frozen, nextPendingBranch)`, and unify `pendingBranch` empty value to `''`.
   - Narrow `window.LensReviewComments` bridge rendering: per-section `Add Comment`, clickable source line / Shift+click range (non-Markdown text & `.puml` Source tab per **Watchpoint #11**), `Add File Comment` for non-Markdown text files, draft editor with `severity` and `textarea[data-draft-key="..."]`, comment cards (`severity`, `state`, `orphaned` badge + original anchor/snippet, `snapshot_sha`, `Edit`/`Delete`/`Publish for Agent` on drafts), `Publish All Drafts`, `Export Review for Agent` modal/drawer (format toggle + copy), orphaned comments panel, and disabled write controls when `branchFrozen === true`.

5. **End-to-End Playwright Browser Suite (`tests/browser/review.spec.mjs` — new)**
   - Mirror `tests/browser/lens.spec.mjs` daemon/socket/state-dir isolation (`XDG_RUNTIME_DIR`, `LENS_STATE_DIR`, `HOME`, `process.env.LENS_BROWSER_TEST_BINARY`, clean `try/finally` `lens stop` + temp cleanup). Zero fixed sleeps.
   - Cover 4 end-to-end journeys: (1) Docs-first sidebar, unchanged relative link, standalone `.puml` Diagram/Source toggle, `Mark Reviewed` persistence across reload; (2) mid-review agent commit + `Apply & Stay Here` keeping `<details>` open and unsaved draft comment intact while flipping §1 to `Updated`; (3) draft comment (`section` + source `lines`) → offline `lens review export --json` excludes drafts → `Publish for Agent` → offline JSON & Markdown export (`schema_version: 1`) → edit lines to orphan published line comment → `lens stop` + reopen restores state with clean `git status --porcelain`; (4) branch switch mid-session → sticky `Branch changed` banner → `Switch Review Context` reload.

## Watchpoints & Carry-Over Notes

- **#3 / #8c / #14:** CLI compatibility (`lens [TARGET]`, `lens --scope`, `lens stop`, `lens review ./export`, rejecting parent/child flag leakage).
- **#4 / #7 / #8b:** Invalid `side`/line ranges, `0`-byte files, idempotent `publish`, concurrent `publish`+`publish` & `edit` LWW.
- **#11:** Standalone `.puml` Source tab allows `lines` comment creation.
- **#13:** UTF-8 char-boundary-safe `section` snippet truncation at `MAX_SNIPPET_CHARS = 240`.
- **#18:** Consistent non-UTF-8 Unix worktree hashing across `lens review` and `lens review export` (reusing `store.rs`).
- **Slice 3 notes:** Extract `resetContextToSnapshot` & `syncBranchFreezeState`, unify `pendingBranch` to `''`, isolate comment/export UI in `review-comments.js`.

## Code Hygiene & Verification Contract

- Pure Production API: zero `#[cfg(test)]` hooks in production code; zero `#[allow(dead_code)]` in `src/review/`.
- Zero function-body comments (only mandatory `// SAFETY:` directives).
- Never modify `docs/`, `Cargo.toml`, `Cargo.lock`, or `package.json`; stage explicit code/asset/test paths only.
- Required verification (all 6 must exit `0`; paste **exact** summary output into the commit message body):
  1. `cargo fmt --check`
  2. `cargo test --locked`
  3. `cargo clippy --locked --all-targets --all-features -- -D warnings`
  4. `cargo package --locked --allow-dirty` (leave pre-existing yanked `pin-project-lite v0.2.17` warning untouched)
  5. `node --check src/viewer/assets/review.js && node --check src/viewer/assets/review-comments.js`
  6. `NODE_PATH=/home/ccwu/Projects/lens/node_modules /home/ccwu/Projects/lens/node_modules/.bin/playwright test tests/browser/review.spec.mjs` (verify no untracked `node_modules/`/`test-results/`/`playwright-report/`)
