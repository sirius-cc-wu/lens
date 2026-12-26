---
type: "Execution Plan"
title: "Release v0.4.0 Prep & Concurrent Stop Flake Fix"
description: "Ephemeral execution brief for fixing the concurrent lens stop stale-socket race, improving CLI failure diagnostics, bumping version to 0.4.0 in Cargo.toml/Cargo.lock, and passing Gate 3 verification before tagging v0.4.0."
id: "EXEC-RELEASE-V0-4-0"
status: "draft"
tags: [execution, release, v0.4.0, bugfix, verification]
generated: { by: "agent/thinker", at: "2026-12-26T16:01:00+08:00" }
---

# Release `v0.4.0` Prep & Concurrent `lens stop` Flake Fix

## Tasks

### 1. Fix Concurrent `lens stop` Stale-Socket Race
- **`src/service/endpoint/unix.rs` (`remove_verified_stale_socket`):**
  - On the second `fs::symlink_metadata(path)` check (`L230`), return `Ok(())` when `error.kind() == std::io::ErrorKind::NotFound` (socket was already unlinked by `Listener::drop` or a concurrent `lens stop`).
  - On `fs::remove_file(path)` (`L247`), return `Ok(())` when `source.kind() == std::io::ErrorKind::NotFound` instead of `Err(EndpointError::AlreadyOwned)`.
  - Add a unit test verifying concurrent `remove_verified_stale_socket` calls on a stale socket all succeed (`Ok(())`).
- **`src/service/server.rs` (`run_background_service`, `L78-L97`):**
  - Guard the shutdown drain loop with `while !connections.is_empty()` so when all connections have already finished at `shutdown_receiver`, the daemon exits immediately instead of idling until `drain_deadline`.
- **`tests/cli.rs` (`concurrent_stop_commands_when_service_running_then_all_succeed_and_exit_zero`, `L196`):**
  - Include `output.status`, `stdout`, and `stderr` in the `assert!(output.status.success(), ...)` message for clear diagnostics on any future failure.

### 2. Bump Crate Version to `0.4.0`
- Update `version = "0.3.1"` → `version = "0.4.0"` in `Cargo.toml`.
- Update the `lens` package version in `Cargo.lock` (`"0.3.1"` → `"0.4.0"`), confirming `git diff Cargo.lock` touches only the `lens` version line with zero dependency changes.

## Constraints
- **Zero edits to `docs/` or `README.md`**.
- **Explicit staging only:** `git add Cargo.toml Cargo.lock src/service/endpoint/unix.rs src/service/server.rs tests/cli.rs` (never `git add .` or `-A`).
- **Zero function-body comments** (preserve existing `// SAFETY:` directive only).
- Pure Production API and enduring domain names only.

## Mandatory Verification (Before Commit)
1. `cargo fmt --check`
2. `cargo test --locked`
3. **20× flake stress test:** `for i in $(seq 1 20); do cargo test --locked --test cli concurrent_stop_commands || exit 1; done` (must pass **20/20**)
4. `cargo clippy --locked --all-targets --all-features -- -D warnings`
5. `cargo package --locked --allow-dirty`
6. `npm run test:browser` (**59/59 passed**)
7. **Gate 3 Verify-Before-Tag:** `cargo build --locked && node scripts/verify-lens.mjs prove-all && node scripts/verify-lens.mjs doctor` (**5/5 passed, `consoleErrors=0`, `pageErrors=0`, `unexpectedHttpResponses=0`, `sandboxCleaned=true`, `22/22` artifacts** — using a temporary symlink to `/home/ccwu/Projects/lens/node_modules` removed via `trap` on exit).
8. Record exact verification counts, `git diff Cargo.lock`, and `git status --porcelain` in commit message AND final stdout report.
