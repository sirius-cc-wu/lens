---
type: "Execution Plan"
title: "PB-9 Wave 2 Execution Brief: Rust Module Boundaries, State Encapsulation & Code-Smell Cleanup"
description: "Ephemeral behavior-preserving execution brief for Wave 2 of lens review refactoring: extract session.rs to break mod.rs cycles, restore A1 purity on export.rs, encapsulate ReviewAppState with Arc<ReviewSnapshot>, split comments.rs by layer, colocate ReviewRecord transitions, decouple markdown.rs, and clean up Tier 1–3 Rust code smells."
id: "EXEC-PB9-REVIEW-WAVE2"
status: "accepted"
tags: [execution, refactoring, architecture, code-smells, review-workbench]
generated: { by: "agent/thinker", at: "2026-12-26T12:30:00+08:00" }
---

# PB-9 Wave 2 Execution Brief: Rust Module Boundaries, State Encapsulation & Code-Smell Cleanup

Governing specs (link-only; zero observable behavior change):
- Requirements: [REQ-REVIEW-WORKBENCH](../requirements/review-workbench.md) (`R1`–`R9`)
- Architecture: [ARCH-REVIEW-WORKBENCH](../architecture/review-workbench.md) (`A1`–`A9`)
- Prior verdicts: [QUAL-REVIEW-WORKBENCH-S4](../verification/qualification-review-workbench-s4.md) (closes Note #1), [QUAL-PB9-REVIEW-WAVE1](../verification/qualification-pb9-wave1-test-harness.md) (optional `state == "draft"` assertion)

## Objective

Realign the Rust `src/review/` and `src/markdown.rs` internal boundaries with `ARCH-REVIEW-WORKBENCH` while preserving **100%** of observable CLI, HTTP, wire-schema (`schema_version: 1`), HTML/DOM, SSE, and `ViewerSession` behavior, **100%** Pure Production API, zero `#[allow(dead_code)]`, and zero `#[allow(clippy::too_many_arguments)]`.

Out of scope for Wave 2 (handled in Wave 3): frontend assets `src/viewer/assets/review*.{js,css}` and `ARCH-REVIEW-WORKBENCH` asset table updates.

## Exact Scope

1. **Break All 6 `mod.rs` Cycles (`src/review/session.rs` — new, `src/review/mod.rs`)**
   - Extract `ReviewSession`, `ReviewLaunchRequest`, `WatchConfig`, `SHUTDOWN_DRAIN_TIMEOUT`, `SystemClock`, `format_rfc3339_utc`, `civil_from_days`, `start_review_session`, `start_review_session_with`, `build_synced_snapshot` (shared with `context_reload`), and offline `export_review` (+ `inspect_file_for_export` wiring) into `src/review/session.rs`.
   - Keep `src/review/mod.rs` strictly to module declarations, intentional `pub(crate)` re-exports, and the 3 `A1` port traits + port DTOs (`WorktreeSnapshot`, `WorktreeIdentity`, `GitPort`, `ReviewStorePort`, `ClockPort`) with **zero** implementation imports from sibling modules.

2. **Restore `A1` Purity on `src/review/export.rs`**
   - Remove `axum`, `GitCliAdapter`, `AtomicJsonReviewStore`, `ReviewAppState`, `views`, and `tokio::task::spawn_blocking` from `src/review/export.rs` (pure sorting/JSON/Markdown only).
   - Move HTTP `export_handler` (`GET /review/export`) into `src/review/routes.rs` and offline `export_review` orchestration into `src/review/session.rs`.

3. **Immutable `Arc<ReviewSnapshot>` & Encapsulated `ReviewAppState` (`snapshot.rs`, `state.rs`, `views.rs`, `routes.rs`)**
   - Store `Arc<ReviewSnapshot>` in `SnapshotCache` with lazy `viewed_files` and `diagrams` maps keyed by `SnapshotId` (evicted together, accounted in `MAX_SNAPSHOT_BYTES`).
   - Make `snapshots`, `record`, `context`, `record_lock`, and `events_tx` private on `ReviewAppState`; introduce `ReviewAppStateInit` (removing `#[allow(clippy::too_many_arguments)]`).
   - Expose cohesive methods on `ReviewAppState`: `resolve_snapshot(Option<SnapshotId>)`, atomic `lookup_diagram(SnapshotId, &str) -> DiagramLookup` (fixing triple-lock TOCTOU in `views.rs::diagram`), transactional `update_record_if_unfrozen` (eliminating 6 hand-rolled transaction copies), `commit_coalesced_snapshot`, `reload_context`, `freeze_branch`, `read_poll_context`, `head_snapshot()`, `record_snapshot()`, `owned_shell_context()`, `owned_shell_context_for(&ReviewSnapshot)`, `branch_context()`, `subscribe_events()`, `shutdown_receiver()`.
   - Update `src/review/test_support.rs` to use live `ReviewAppState` methods (zero `#[cfg(test)]` hooks in production).

4. **Split `comments.rs` by Layer & Colocate `ReviewRecord` State Machine (`types.rs`, `anchors.rs` — new, `comments.rs`, `containment.rs`)**
   - Compose `#[serde(flatten)] key: SectionKey` in `Anchor::Section` (byte-identical wire schema), `MarkReviewedScope::Section`, and `ExportAnchor::Section`.
   - Add transition methods on `ReviewRecord` (`add_draft`, `edit_draft`, `delete_draft`, `publish`, `publish_all`, `mark_sections_reviewed`) returning typed `RecordMutationError`.
   - Extract pure domain `src/review/anchors.rs` (zero `axum`): anchor validation, baseline hashing/snippets, unified `FileAnchorState` (removing duplicate `ExportFileState`), `evaluate_comment_orphaned`, `recompute_orphaned_comments_*`.
   - Slim `src/review/comments.rs` to thin HTTP handlers + `decode_comment_json` + `parse_comment_id` + `resolve_head_orphan_and_order` calling `load_cached_file_entry` directly inside `spawn_blocking` (removing single-caller `load_comment_entries_for_paths`, closing `QUAL-REVIEW-WORKBENCH-S4` Note #1).
   - Introduce `ContainedScope<'a>` in `src/review/containment.rs` to eliminate the 3-field `(worktree, tracked_paths, visible_untracked_paths)` data clump.

5. **Decouple `src/markdown.rs` from Review Routes & Section DOM**
   - Remove `SectionWrapper`, `section_open_html`, `render_review_markdown_with_sections`, `render_review_standalone_plantuml`, `resolve_review_link`, and `with_snapshot_query` from `src/markdown.rs`.
   - Expose review-agnostic hooks (`render_markdown_with_hooks`, `render_standalone_plantuml_with_url`, `split_frontmatter_body`, `is_section_container_start`/`end`, `split_link_suffix`, `is_valid_source_suffix`, `LENS_OPTIONS`).
   - Move review link/query/section-DOM logic and review-specific tests into `src/review/sections.rs` / `src/review/page.rs`.

6. **Remaining Tier 1–3 Rust Code-Smell Cleanups**
   - `page.rs`: `TextViewInput<'a>` for `render_text_view` (removing `too_many_arguments`) and `build_shell_body_parts`.
   - `watch.rs`: `poll_worktree_once` (`PollOutcome`), `coalesce_pending_changes`, `partition_changed_paths` (max nesting `<= 3`).
   - `sections.rs`: `collect_top_level_headings`, `build_preamble_section`, `build_heading_sections`.
   - `git.rs`: `parse_diff_entry` with guard clauses in `parse_raw_diff_z`.
   - `comments_tests/validation_and_errors.rs`: assert `created["state"] == "draft"` in `puml_line_comment_then_creates_draft`.

## Invariance & Verification Contract

- Zero behavior drift, zero `#[cfg(test)]` hooks in production, zero `#[allow(dead_code)]`, zero `#[allow(clippy::too_many_arguments)]`, zero function-body comments (only `// SAFETY:`), enduring domain names (`T8`).
- Never modify `docs/`, `Cargo.toml`, `Cargo.lock`, `package.json`, or `src/viewer/assets/review*.{js,css}`. Stage explicit paths only.
- All checks must exit `0` (exact summary pasted into commit body):
  1. `cargo fmt --check`
  2. `cargo test --locked`
  3. `cargo clippy --locked --all-targets --all-features -- -D warnings`
  4. `cargo package --locked --allow-dirty`
  5. Static boundary audit (`allow(dead_code)`/`too_many_arguments` = 0 in `src/review/`, `axum`/`GitCliAdapter`/`AtomicJsonReviewStore`/`ReviewAppState` = 0 in `export.rs` prod, `/review/view`/`review-section` = 0 in `markdown.rs`, acyclic `src/review/` graph)
  6. Playwright `tests/browser/review.spec.mjs`
