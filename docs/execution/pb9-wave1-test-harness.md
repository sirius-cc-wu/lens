---
type: "Execution Plan"
title: "PB-9 Wave 1 Execution Brief: Review Test Harness Consolidation & Deterministic Watcher Tests"
description: "Ephemeral behavior-preserving execution brief for Wave 1 of lens review refactoring: shared test_support (T1-T3), virtual-clock watcher tests (T5), decomposed routes_tests/ and comments_tests/ (T6), parameterized matrices (T4), compile-time constant check (T7), and RAII CLI/Playwright fixtures."
id: "EXEC-PB9-REVIEW-WAVE1"
status: "accepted"
tags: [execution, refactoring, test-design, review-workbench]
generated: { by: "agent/thinker", at: "2026-12-26T11:25:00+08:00" }
---

# PB-9 Wave 1 Execution Brief: Review Test Harness Consolidation & Deterministic Watcher Tests

Governing specs (link-only; zero observable behavior change):
- Requirements: [REQ-REVIEW-WORKBENCH](../requirements/review-workbench.md)
- Architecture: [ARCH-REVIEW-WORKBENCH](../architecture/review-workbench.md)
- Prior verdict: [QUAL-REVIEW-WORKBENCH-S4](../verification/qualification-review-workbench-s4.md) (Note #3: `Drop` guard on temp dir in `export.rs`)

## Objective

Consolidate the `lens review` test suite (`T1`–`T8`) behind a single `#[cfg(test)]` `test_support` module, eliminate all 9 non-RAII temp-dir and `chmod` cleanup leaks, make watcher coalescing and branch-switch tests deterministic with `tokio::time::Instant` + paused virtual time, decompose oversized `routes.rs` and `comments.rs` test modules into focused submodules (`<= ~45` LOC per test), and introduce RAII CLI and Playwright fixtures — preserving **100%** of behavioral assertions and **100%** Pure Production API.

Out of scope for Wave 1 (handled in Waves 2–3): Rust production boundary refactors (`session.rs`, pure `export.rs`, `ReviewAppState` encapsulation, `comments.rs` layer split, `markdown.rs` decoupling) and frontend `review.js` decomposition.

## Exact Scope

1. **Virtual-Clock Alignment (`src/review/watch.rs`, `Cargo.toml` `[dev-dependencies]`)**
   - Replace `std::time::Instant` with `tokio::time::Instant` in `src/review/watch.rs` so `elapsed()` advances with `tokio::time::sleep` under paused virtual time.
   - Add `tokio = { version = "=1.35.1", features = ["test-util"] }` under `[dev-dependencies]` in `Cargo.toml` (only if `Cargo.lock` remains byte-identical!).
   - Rewrite both watcher tests with `#[tokio::test(start_paused = true)]`, `tokio::time::advance(...)`, and a `Notify` poll hook on `ConfigurableGit`.
   - Remove exact `elapsed() <= SHUTDOWN_DRAIN_TIMEOUT` flakiness in `src/review/mod.rs` SSE shutdown test while still proving immediate stream closure on `stop()`.
   - Convert SSE frame formatting test in `routes_tests/sections_and_events.rs` to in-process `tower::ServiceExt::oneshot` streaming (no TCP socket bind / `2s` deadline).

2. **Shared Test Support Module (`src/review/test_support.rs` — new, `#[cfg(test)] pub(crate) mod test_support;` in `src/review/mod.rs`)**
   - **`T3`:** `ConfigurableGit` (initial/updated `Result<WorktreeSnapshot, String>`, `current_branch` override, `identity`, optional `Arc<Notify>` poll observer), `InMemoryStore` (`.with_record`, `.set_fail_save`, `.saved_records`, `.last_saved`), and `FixedClock::new(&str)` — replacing all 13 duplicated port stubs across `mod.rs`, `routes.rs`, `watch.rs`, `comments.rs`, and `export.rs`.
   - **`T1`:** RAII `TempWorktree` (unique temp dir, `.write`, `.write_mode` / `.chmod_guarded` restoring writable `0o700`/`0o600` permissions in `Drop` before `remove_dir_all`) and `ReviewTestHarness` (`.get`, `.get_json`, `.post_json`, `.patch_json`, `.delete`, `.unauthed_get`, `.push_snapshot`, `.assert_security_headers`).
   - **`T2`:** Fluent `SnapshotBuilder`, `CommentBuilder`, and compact JSON request helpers.

3. **`T6` Test Suite Decomposition (`<= ~45` LOC per test)**
   - `src/review/routes.rs`: replace inline `mod tests` with `#[cfg(test)] #[path = "routes_tests/mod.rs"] mod tests;` (`mod.rs`, `files_and_views.rs`, `diagrams_and_assets.rs`, `sections_and_events.rs`).
   - `src/review/comments.rs`: replace inline `mod tests` with `#[cfg(test)] #[path = "comments_tests/mod.rs"] mod tests;` (`mod.rs`, `crud_and_publish.rs`, `validation_and_errors.rs`, `orphan_tracking.rs`).
   - `src/review/export.rs`: reuse `TempWorktree` (closing `QUAL-REVIEW-WORKBENCH-S4` Note #3 + sibling `chmod 0o000` leak), `ReviewTestHarness`, `CommentBuilder`, and table-driven HTTP format/auth checks.
   - `src/review/{mod,watch,git,containment,store,snapshot,types}.rs`: reuse `test_support` types and eliminate remaining manual `remove_dir_all` / unguarded `chmod` leaks.

4. **`T4` & `T7` Cleanups**
   - Parameterize CLI parse matrix in `src/main.rs`, `resolve_state_dir` table in `src/review/store.rs`, error-code matrices in `comments_tests/validation_and_errors.rs` and `routes_tests/sections_and_events.rs`, and add `render_review_links` helper in `src/markdown.rs` tests.
   - Replace runtime `assert_eq!(MAX_SNIPPET_CHARS, 240);` in `src/review/types.rs` with `const _: () = assert!(MAX_SNIPPET_CHARS == 240);`.

5. **CLI & Playwright Fixtures (`tests/cli.rs`, `tests/browser/review.spec.mjs`)**
   - Extract RAII `ReviewCliFixture` (with `Drop` cleanup) for the 4 review CLI tests in `tests/cli.rs`.
   - Factor repeated `startReviewFixture` / `try/finally` into Playwright `test.extend({ reviewFixture })`, add `child.kill()` in `runCommand`'s timeout handler, and align test names with `<condition_or_action>_then_<observable_result>`.

## Invariance & Verification Contract

- **100% behavior-preserving**; zero dropped test scenarios or weakened assertions; zero `#[ignore]`.
- Pure Production API: zero `#[cfg(test)]` hooks in production code; zero `#[allow(dead_code)]` in `src/review/` production code; zero function-body comments (only `// SAFETY:`); enduring domain names (`T8`).
- Never modify `docs/`, `Cargo.lock`, or `package.json`. Stage explicit paths only.
- All 6 checks must exit `0` (paste **exact** summary outputs into the commit message body):
  1. `cargo fmt --check`
  2. `cargo test --locked`
  3. `cargo clippy --locked --all-targets --all-features -- -D warnings`
  4. `cargo package --locked --allow-dirty` (leave pre-existing yanked `pin-project-lite v0.2.17` warning untouched)
  5. `node --check tests/browser/review.spec.mjs`
  6. `NODE_PATH=/home/ccwu/Projects/lens/node_modules /home/ccwu/Projects/lens/node_modules/.bin/playwright test --config /home/ccwu/Projects/lens.worktrees/refactor-review-test-harness/playwright.config.mjs tests/browser/review.spec.mjs`
