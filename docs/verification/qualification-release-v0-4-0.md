---
type: "Qualification Verdict"
title: "Gate 2 & Gate 3 Qualification Verdict: Release v0.4.0 & Concurrent Stop Flake Fix"
description: "Stage 5 Gate 2 and Gate 3 verification receipt for release/v0.4.0 (51fed92..5e12d60) resolving the concurrent lens stop stale-socket and Linux ECONNRESET races, shortening the macOS SUN_LEN fixture, bumping crate version to 0.4.0, and passing all 406 Rust tests, 50/50 stop stress runs, 59 Playwright tests, and 5/5 verification harness checks."
id: "QUAL-RELEASE-V0-4-0"
status: "completed"
verified: { by: "process:gate2", at: "2026-12-26" }
tags: [verification, gate-2, gate-3, release, v0.4.0]
generated: { by: "agent/thinker", at: "2026-12-26T16:30:00+08:00" }
---

# Gate 2 & Gate 3 Qualification Verdict: Release `v0.4.0` & Concurrent `lens stop` Flake Fix

- **Verdict:** **`VERIFIED`** (unanimous `APPROVE` carried forward from R2 + `VERIFIED` on R3; Gate 3 `5/5` passed)
- **Branch / Commits:** `release/v0.4.0` over base `ed5dbd4` on `main` (docs `7400e3a`, initial fix & bump `51fed92`, macOS `SUN_LEN` test fix `a05d2f4`, Linux `ECONNRESET` fix `487a4d4`, timeout test `5e12d60`)
- **Governing Specs:** [FEAT-04](../requirements/background-viewer-service.md) (`UC-12`), [FEAT-04-REQ-STOP](../requirements/background-viewer-service/server-stop.md), [ADR-022](../decisions/adr-022-per-user-background-service.md), [ADR-024](../decisions/adr-024-background-service-stop-command.md), [ADR-028](../decisions/adr-028-unix-only-platform-scope.md), [ADR-029](../decisions/adr-029-review-workbench-boundaries.md)

## Gate 2 Review Summary

| Round | Commit(s) | `code-review-and-quality` | `spec-qualification` | Summary |
|---|---|---|---|---|
| Round 1 | `51fed92` | **`APPROVE`** (`0` blocking, `1` `Nit`) | **`VERIFIED`** (`5/5` pillars, `0` blocking) | Confirmed `remove_verified_stale_socket` returns `Ok(())` on `NotFound` while preserving all live-socket/non-socket/UID/dev-ino checks, `while !connections.is_empty()` exits promptly with no active connections, CLI diagnostics include status/stdout/stderr, and `Cargo.toml`/`Cargo.lock` bump strictly `lens` `0.3.1 → 0.4.0`. |
| Round 2 | `a05d2f4`, `487a4d4` | **`APPROVE`** (`0` blocking, `1` `Consider`, `1` `Optional`, `1` `FYI`) | **`UNVERIFIED`** (`F1` missing post-`51fed92` receipt, `F2` missing persistent `is_disconnect()` timeout test) | Verified `EndpointError::is_disconnect()` (`ConnectionReset \| ConnectionAborted`), retry-on-disconnect in `stop_background_service_with` without premature `clean_stale_endpoint()`, and macOS `SUN_LEN` fixture shortening (`"concurrent-stale-remove"` → `"stale-rm"`). |
| Round 3 (Option 3B Case B) | `5e12d60` | *Carried forward `APPROVE` from R2* (additive test only) | **`VERIFIED`** (`5/5` pillars, `0` blocking, `0` non-blocking) | Closed `F2` with `stop_when_connect_persistently_resets_then_times_out_without_reporting_not_running` (`+24` lines in `src/service/client.rs` `mod tests`) and closed `F1` with commit-body verification receipt reconciled against `406` tests. |

## Gate 2 & Gate 3 Verification Evidence

### Rust & Stress Suite (`5e12d60` / `487a4d4`)
1. `cargo fmt --check` — exit `0`
2. `cargo test --locked` — **`406 passed, 0 failed, 0 ignored`** (`381` lib, `9` bin, `16` CLI, `0` doc)
3. 50× flake stress test on `487a4d4` (`cargo test --locked --test cli concurrent_stop_commands_when_service_running_then_all_succeed_and_exit_zero -- --exact`) — **`50/50 passed`**
4. `cargo clippy --locked --all-targets --all-features -- -D warnings` — exit `0` (`0` warnings)

### Packaging, Browser & Gate 3 Harness (`51fed92` — unchanged by `a05d2f4..5e12d60` Rust unit/retry edits)
5. `cargo package --locked --allow-dirty` — exit `0` (`165` files; pre-existing upstream `pin-project-lite v0.2.17` yank notice untouched)
6. `npm run test:browser` — **`59/59 passed`** (`1.0m`)
7. Gate 3 Verify-Before-Tag (`cargo build --locked && node scripts/verify-lens.mjs prove-all && node scripts/verify-lens.mjs doctor`): **`5/5` passed, `22/22` artifacts verified, `consoleErrors=0`, `pageErrors=0`, `unexpectedHttpResponses=0`, `sandboxCleaned=true`**

## Non-Blocking Notes

- **`Nit` (`src/service/server.rs:89`):** Inside `while !connections.is_empty()`, the `if !connections.is_empty()` guard on `connections.join_next()` is now redundant (harmless, Clippy-clean).
- **`Consider` (`src/service/client.rs:139-145, 174-179`):** `error.is_busy() || error.is_disconnect()` repeats at three sites and could be extracted to `EndpointError::is_retryable_connect()`; the post-I/O verify loop arm (`L174-179`) duplicates the wildcard sleep arm below it (`L191-193`) and can be simplified in a follow-up cleanup.
