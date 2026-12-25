---
type: "Execution Plan"
title: "Slice 3 Execution Brief: AST Sections, SnapshotCache, Watcher SSE & Mark Reviewed"
description: "Ephemeral zero-HIL execution brief for Slice 3 of lens review: pure AST section partitioning, bounded SnapshotCache, supervised watcher with coalesced SSE events, Mark Reviewed tracking, sticky Apply & Stay Here, and POST /review/context/reload."
id: "EXEC-REVIEW-WORKBENCH-S3"
status: "accepted"
tags: [execution, review-workbench, slice-3]
generated: { by: "agent/thinker", at: "2026-12-26T05:33:00+08:00" }
---

# Slice 3 Execution Brief: AST Sections, SnapshotCache, Watcher SSE & Mark Reviewed

Governing specs (link-only; do not duplicate rules):
- Requirements: [REQ-REVIEW-WORKBENCH](../requirements/review-workbench.md) (`R4`, `R5`, `R8`, `R9.1`, `R9.2`, `R9.3`, `R9.4`, `OC-RW-2`, `OC-RW-3`)
- Architecture: [ARCH-REVIEW-WORKBENCH](../architecture/review-workbench.md) (`A1`, `A4`, `A5`, `A6`, `A7`, `A8`, `A9`)
- Glossary: [glossary.md](../glossary.md)
- Accepted ADRs: [ADR-002](../decisions/adr-002-loopback-viewer-scope.md), [ADR-007](../decisions/adr-007-poll-known-document-paths.md), [ADR-017](../decisions/adr-017-session-plantuml-server.md), [ADR-024](../decisions/adr-024-background-service-stop-command.md), [ADR-027](../decisions/adr-027-native-parser-math-pulldown-cmark-013.md), [ADR-028](../decisions/adr-028-unix-only-platform-scope.md)
- Prior verdict (non-blocking notes): [QUAL-REVIEW-WORKBENCH-S2](../verification/qualification-review-workbench-s2.md)

## Objective

Add live AST Markdown section tracking (`review::sections`), bounded multi-snapshot caching (`review::snapshot`), supervised worktree polling and coalesced SSE notifications (`review::watch` + `GET /review/events`), persisted `Mark Reviewed` tracking (`POST /review/sections/reviewed`), sticky `Apply & Stay Here` context preservation, and branch-switch freeze/reload (`POST /review/context/reload`).

Out of scope for Slice 3 (deferred to Slice 4): comments CRUD/publish lifecycle, `orphaned` comment computation, offline CLI/HTTP `lens review export`, and `tests/browser/review.spec.mjs`.

## Exact File & Wiring Scope

1. **`src/markdown.rs`**
   - Keep existing `render` and `render_standalone_plantuml` behavior unchanged.
   - Expose `pub(crate)` helper `split_frontmatter_body(markdown: &str) -> (&str, &str)` returning `(frontmatter_raw, body)` so `review::sections` and `markdown` share identical frontmatter boundary parsing.
   - Extend `render_review_markdown` (or add `render_review_markdown_with_sections`) to parse the full `frontmatter.body` in ONE `Parser::new_ext(body, LENS_OPTIONS).into_offset_iter()` pass (preserving cross-section reference-style links and footnotes), wrapping the optional preamble and each top-level heading (`container_depth == 0`, handling both ATX and Setext headings, ignoring `#` inside code blocks and headings nested in blockquotes/lists) in `<section class="review-section" data-section-key="{escaped_key_id}" data-section-state="{state}" data-heading-level="{level}">...</section>` using a supplied section-state lookup callback.

2. **`src/review/sections.rs`** (new)
   - Pure AST section partitioning (`A5`, `R5`, **Watchpoints #1, #10, #16**) with zero network/IPC/fs side effects.
   - `MarkdownSection { key: SectionKey, key_id: String, title: String, level: u8, hash: String }` and `SectionReviewStatus` (`Unreviewed | Reviewed | Updated`).
   - `partition_markdown_sections(markdown: &str) -> Vec<MarkdownSection>`:
     - Uses `split_frontmatter_body` + `Parser::new_ext(body, LENS_OPTIONS).into_offset_iter()`.
     - Tracks `container_depth` across `Tag::BlockQuote`, `Tag::List`, `Tag::Item` so only top-level headings split sections.
     - Builds structural `heading_path: Vec<String>` stack by `HeadingLevel` and per-path `occurrence: usize` counter.
     - Emits optional preamble (`SectionKey::preamble()`, `level = 0`, `title = "Preamble"`) when content before the first top-level heading (frontmatter + leading text) has non-whitespace characters.
     - Computes `hash` via lowercase hex SHA-256 of `CRLF -> LF` normalized slice with per-line trailing `[' ', '\t']` trimmed.
   - `evaluate_section_statuses(sections: &[MarkdownSection], reviewed: Option<&BTreeMap<String, String>>) -> Vec<EvaluatedSection>`: unmarked → `Unreviewed`, matching hash → `Reviewed`, changed hash → `Updated`.
   - Focused unit tests: `#` inside fenced/indented code blocks, Setext headings (`===`/`---`), headings nested inside `>` blockquotes and lists, duplicate sibling/cousin headings (`Rule 1 > Examples` vs `Rule 2 > Examples`), CRLF/trailing-whitespace hash invariance, preamble presence/absence, and empty document.

3. **`src/review/snapshot.rs`** (new)
   - Bounded `SnapshotCache` (`MAX_RETAINED_SNAPSHOTS = 16`, `MAX_SNAPSHOT_BYTES = 32 * 1024 * 1024`, `A5`, **Watchpoints #12, #21**).
   - `CachedFileEntry` (`Text { content, byte_size, revision, sections }` | `Oversized { byte_size, max_allowed, revision }` | `Binary { revision }` | `Deleted`) with estimated byte accounting.
   - `ReviewSnapshot`: `id: SnapshotId`, `branch: BranchKey`, `base: String`, `head_sha: CommitSha`, `tracked_paths`, `visible_untracked_paths`, `changed_files`, `changed_lookup`, `deleted_paths`, `changed_contents: HashMap<String, CachedFileEntry>`, `viewed_files: IndexMap<String, CachedFileEntry>`, `diagrams: HashMap<String, Diagram>`, `total_bytes: usize`.
   - `build_review_snapshot(id, worktree_snapshot)` loads all changed files via `containment::open_and_read_contained` (called inside `spawn_blocking`) and partitions Markdown files via `sections::partition_markdown_sections`.
   - `SnapshotCache`: monotonic `next_id` (never resets on context reload), `insert` evicts oldest snapshots while `len > 16 || total_bytes > 32 MiB` (never evicting active head), `get_for_branch(id, branch)` enforces both existence and matching `BranchKey`, `cache_viewed_file_on_head` enforces `MAX_SNAPSHOT_BYTES` (evicting oldest non-changed `viewed_files` first, then oldest non-head snapshots), `clear_and_reset(new_head)` for branch reload.
   - Unit tests: count eviction (17th insert evicts oldest, keeps head), byte-budget eviction (never evicting head), cross-branch `get_for_branch` rejection, and `viewed_files` caching/eviction.

4. **`src/review/git.rs` & `src/review/mod.rs`**
   - Add `fn current_branch<'a>(&'a self, worktree: &'a Path) -> Pin<Box<dyn Future<Output = Result<BranchKey, GitError>> + Send + 'a>>` to `GitPort`, implemented in `GitCliAdapter` via existing `resolve_branch_key`.
   - Add `WatchConfig { poll_interval: Duration, coalesce_window: Duration, max_coalesce_delay: Duration }` (`Default`: `500ms`, `250ms`, `1000ms` per `A6`) as a constructor seam on `start_review_session_with` (zero `#[cfg(test)]` hooks).
   - Update `ReviewSession` to hold `watcher_task: JoinHandle<()>` and `stop()` per `A9`: set `shutdown_watch = true`, send `oneshot`, abort `watcher_task`, and await `server_task` within `SHUTDOWN_DRAIN_TIMEOUT` (`1000ms`). Update `Drop` to also abort `watcher_task`.
   - Strip `#[allow(dead_code)]` for items consumed in Slice 3 (`ReviewStorePort::save`, `store::save_record_file`, `SectionKey::preamble`, `SectionKey::section_key_id`). Update remaining still-unused scaffolding comments (`ClockPort`, `SystemClock`, `format_rfc3339_utc`, `civil_from_days`, `MAX_SNIPPET_CHARS`, `CommentId`, `CommentBody`, `LineRange`, `Anchor`, `ReviewComment::snapshot_sha`) to `Slice 4`.

5. **`src/review/watch.rs`** (new)
   - `ReviewEvent` (`WorktreeUpdated { snapshot_id, head_sha, short_head, head_changed, changed_file_count, updated_section_count }`, `BranchChanged { old_branch, new_branch }`, `StateSynced`).
   - Supervised loop (`POLL_INTERVAL = 500ms`, `COALESCE_WINDOW = 250ms`, `MAX_COALESCE_DELAY = 1000ms`, `BROADCAST_CAPACITY = 64`), cancelling promptly via `tokio::select!` on `shutdown_watch`.
   - Checks `git.current_branch(&worktree)` FIRST on each poll so switching to an incompatible/orphan branch still enters `branch_frozen` and emits `BranchChanged` (`R9.2 Ex 9.3`).
   - Lightweight fingerprint combines `branch`, `head_sha`, sorted `(path, status)` of `changed_files`, and `(size, mtime)` metadata of non-deleted changed files + head `viewed_files` (stat in `spawn_blocking`).
   - Coalesces rapid bursts (`250ms` quiet / `1000ms` max cap), builds the new `ReviewSnapshot` in `spawn_blocking`, inserts into `SnapshotCache`, updates `record.section_orders` for changed Markdown files and persists via `store.save` only when changed (and not `branch_frozen`), and broadcasts `WorktreeUpdated` with accurate `updated_section_count`.

6. **`src/review/routes.rs` & `src/review/page.rs`**
   - Tighten `render_notice_view` in `src/review/page.rs` from `pub(super)` to private `fn` (Slice 2 non-blocking nit).
   - Shared `Arc<ReviewAppState>` holding `Arc<dyn GitPort>`, `Arc<dyn ReviewStorePort>`, `RwLock<SnapshotCache>`, `RwLock<ReviewRecord>`, `RwLock<SessionContextState>` (`branch_frozen`, `pending_branch`), `broadcast::Sender<ReviewEvent>`, `watch::Receiver<bool>` shutdown, and async `tokio::sync::Mutex<()>` serializing record mutations/reloads.
   - `GET /review/files`: serve from `SnapshotCache::head()`, include per-Markdown `section_counts` (`total`, `reviewed`, `updated`, `unreviewed`), `orphaned_count`, `branch_frozen`, and `pending_branch`.
   - `GET /review/view/*path`: resolve requested `?snapshot_id=` (default head) via `SnapshotCache::get_for_branch` (`HTTP 409` if unknown/evicted/cross-branch); enforce **Watchpoint #21** (on non-head snapshot, unchanged linked files resolve strictly from `viewed_files` or return `HTTP 409`, while unauthorized paths return `HTTP 404`); include `sections[]` in JSON and section wrappers in Markdown HTML; store rendered diagrams into that specific snapshot.
   - `GET /review/diagrams/:snapshot_id/:diagram_key`: lookup via `SnapshotCache::get_for_branch` (`HTTP 409` if evicted/mismatched, `HTTP 404` if missing).
   - `POST /review/sections/reviewed` (`R5`, `OC-RW-3`, `A8`): validate `branch_frozen` (`409 branch_changed`), `snapshot_id` (`409`), path authorization (`404`), Markdown `Text` file + valid `SectionKey` (`400`), non-head uncached unchanged file (`409`), hash strictly against the requested `snapshot_id` (preserving `R9.1 Ex 9.2`), persist via `store.save` (rolling back in-memory record on error), broadcast `StateSynced`, return `200 { path, snapshot_id, sections }`.
   - `GET /review/events`: `axum::response::sse::Sse` stream using `futures_util::stream::unfold` with `15s` keepalive, emitting `worktree_updated`, `branch_changed`, `state_synced`, `resync` (on `RecvError::Lagged`), and closing immediately when `shutdown_watch` turns `true` (`A6`, `A9`).
   - `POST /review/context/reload`: invoke live `git.inspect_worktree` retaining explicit CLI `--base`; return `HTTP 409 { "error": "base_incompatible", "message": "..." }` leaving existing context/store untouched on error (**Watchpoint #8a**, `R9.2 Ex 9.3`); on success, `store.load` new branch record first, build new snapshot, reset `SnapshotCache`, clear `branch_frozen`, broadcast `StateSynced`, return `200` `FilesResponse`.
   - Integration tests covering: `POST /review/sections/reviewed` (`200` section & file, `400` non-Markdown/deleted/oversized/binary/unknown key, `404` `../x.md`, `409` unknown/evicted `snapshot_id` & `branch_frozen`, `R9.1 Ex 9.2` marking older snapshot then observing `Updated` on head), **Watchpoint #21**, watcher coalescing (`5` rapid saves → `1` `worktree_updated` event), branch switch freeze + `POST /review/context/reload` (success & `409 base_incompatible` with zero corruption), and `ReviewSession::stop()` closing an open `/review/events` SSE stream within `SHUTDOWN_DRAIN_TIMEOUT`.

7. **`src/viewer/assets/review.{js,css}`**
   - Apply Slice 2 non-blocking fixes: guard Mermaid `.then` with `if (!target.isConnected) return;`, return `false` from `highlightSourceTarget` when `.source-table tbody tr` is empty, and scroll to `(0, 0)` on unmatched `#fragment` on new-file navigation.
   - Render section status pills (`Unreviewed`/`Reviewed`/`Updated`) + per-section `Mark Reviewed` buttons + header `Mark File Reviewed` button calling `POST /review/sections/reviewed` with `activeSnapshotId` and updating sidebar counts in place.
   - Connect `EventSource('/review/events?token=...')` with `500ms -> 10s` exponential backoff reconnect (never auto-reloading).
   - On `worktree_updated`: show sticky bar (`New commit <short_head> (<N> files, <M> sections updated) — [Apply & Stay Here]` or `Worktree updated (...) — [Apply & Stay Here]`) without moving scroll, collapsing `<details>`, or clearing inputs.
   - `Apply & Stay Here`: capture scroll offset, active heading/`#L` anchor + parent heading path, open `<details>`, and unsaved draft input values (`[data-draft-key]`); fetch latest `/review/files` + `/review/view/*?snapshot_id=<latest>&format=json`; swap DOM in place (revoking Mermaid Blob URLs), restore open `<details>`, draft inputs, and active anchor (falling back to nearest surviving parent heading or top if deleted).
   - On `branch_changed`: show sticky branch banner (`Branch changed from <old> to <new> — reload to switch context`) + `Switch Review Context` button calling `POST /review/context/reload` and displaying `base_incompatible` errors inline without corrupting current state.
   - On `state_synced`/`resync`: refresh sidebar and section badges in place without replacing document DOM or clobbering active inputs.

## Watchpoints & Carry-Over Notes

- **#1 / #16:** AST section partitioning via `into_offset_iter()`, ignoring `#` in fenced/indented code blocks and container-nested headings (`>`, lists), supporting Setext headings and shared frontmatter offsets.
- **#8a:** `Switch Review Context` inline error with zero state corruption when target branch has no common ancestor with retained `--base`.
- **#10:** Preamble key `heading_path: []`, `occurrence: 0`.
- **#12:** Bounded snapshot retention (`16` snapshots / `32 MiB`, never evicting active head).
- **#21:** Non-head `snapshot_id` resolves unchanged linked files strictly from `viewed_files` or returns `HTTP 409`.
- **Slice 2 notes:** Mermaid `target.isConnected` guard, `highlightSourceTarget` returning `false` on empty table, scroll reset on unmatched `#fragment`, private `render_notice_view`.

## Code Hygiene & Verification Contract

- Pure Production API: zero `#[cfg(test)]` hooks in production code.
- Zero function-body comments (only mandatory `// SAFETY:` directives).
- Never modify `docs/`, `Cargo.toml`, or `Cargo.lock`; stage explicit code/asset/test paths only.
- Required verification (all must exit `0`; paste **exact** summary output into the commit message body):
  1. `cargo fmt --check`
  2. `cargo test --locked`
  3. `cargo clippy --locked --all-targets --all-features -- -D warnings`
  4. `cargo package --locked --allow-dirty` (leave pre-existing yanked `pin-project-lite v0.2.17` warning untouched)
  5. `node --check src/viewer/assets/review.js`
