---
type: "Qualification Verdict"
title: "Review Workbench Foundation Qualification Record"
description: "Gate 2 dual-lane qualification verdict for the review-workbench foundation: CLI routing, additive ProtocolVersion(1) IPC, concurrent stop drain, Git adapter, POSIX containment, and owner-private JSON store."
id: "QUAL-REVIEW-WORKBENCH-S1"
status: "completed"
verified: { by: "process:gate2", at: "2026-12-26" }
tags: [verification, qualification, review-workbench, gate-2]
generated: { by: "agent/thinker", at: "2026-12-26T03:31:00+08:00" }
---

# Review Workbench Foundation Qualification Record

**Binary Verdict:** `VERIFIED`

**Audited Branch / HEAD:** `docs/review-workbench-architecture` @ `b53b510` (commits `51217a8`, `3a427b0`, `ddee0a1`, `b53b510` over base `7491955`)

**Governing Artifacts:**
- [REQ-REVIEW-WORKBENCH](../requirements/review-workbench.md) (`R1`, `R2`, `R3` containment, `R8`, `R9.4`)
- [ARCH-REVIEW-WORKBENCH](../architecture/review-workbench.md) (`A1`, `A2`, `A3`, `A4`, `A7`, `A8` security headers, `A9`)
- Accepted ADRs: `ADR-002`, `ADR-017`, `ADR-022`, `ADR-024`, `ADR-025`, `ADR-027`, `ADR-028`

## Rule & Invariant Traceability

| Rule / Invariant | Verification Basis | Status |
| :--- | :--- | :--- |
| `R1` / `A2` CLI & additive `ProtocolVersion(1)` IPC | `lens review [PATH] [--base <REF>]`, `lens ./review`, `lens --scope target review` rejection, `ServiceRequest::Review` with `LENS_STATE_DIR` / `XDG_STATE_HOME` anchored to `invocation_directory`, EOF/`MalformedJson` → `lens stop` hint, live client-to-server IPC round-trip test. | `VERIFIED` |
| `R2` / `A3` `GitCliAdapter` | `git -C ... -- -z` explicit args, regular-file `PATH` normalization, loud fail on bad `--base`, dangling `origin/HEAD` fallthrough, qualified ref lookup, `NoDefaultBase`, `git diff -z --raw -M` excluding `120000`/`160000`, non-UTF-8 Unix worktree/common-dir byte decoding, `spawn_blocking` offload. | `VERIFIED` |
| `R3` (containment) / `A3` POSIX containment | Segment & case-insensitive `.git` rejection, `tracked_paths` + `visible_untracked_paths` allowlist with self-enforcing `!has_hidden_segment`, untracked `.gitignore` rejection vs tracked `.gitignore` acceptance, `O_NOFOLLOW | O_NONBLOCK` single-open + `fstat`, exact `2,097,152`-byte cap before NUL/UTF-8 check. | `VERIFIED` |
| `R8` / `A7` Owner-private JSON store | `LENS_STATE_DIR` → `$XDG_STATE_HOME/lens/review` → `$HOME/.local/state/lens/review` (relative `XDG_STATE_HOME` ignored), left-to-right intermediate canonicalization with un-dereferenced leaf (`<symlink>`, `<symlink>/`, `<symlink>/.`, `<nonexistent>/../<symlink>` rejected with `UnsafeStatePath`), repo/`git-common-dir` rejection, `0o500` read-only dir preserved, `0o700`/`0o600` + writability probe, non-UTF-8 `WorktreeRoot` key hashing, `O_NOFOLLOW` load, temp-sync-rename + parent fsync, `spawn_blocking`. | `VERIFIED` |
| `R9.4` / `A9` Graceful shutdown & concurrent drain | `ReviewSession` holds `shutdown_watch` (`send_replace(true)`) + `oneshot`; `ServiceController::stop` drains retained `ManagedSession::{Document, Review}` concurrently via `join_all` within `1000ms` before replying `ServiceResponse::Stopped`. | `VERIFIED` |
| `A1` / `A4` / `A8` (headers) | Ports (`GitPort`, `ReviewStorePort`, `ClockPort`) colocated in `src/review/mod.rs`; zero `#[cfg(test)]` hooks in production code; `Content-Security-Policy`, `Referrer-Policy: no-referrer`, and `Cache-Control: no-store` on both `HTTP 401` and `HTTP 200`; `ReviewComment` draft/`Anchor::File` invariants & `Severity` ordering tested; all scaffolding items carry `// Scaffolding: consumed in Slice <2|3> (PR #26)`. | `VERIFIED` |

## Gate 2 Dual-Lane Consensus Receipt

- **Round 1 (`51217a8`):** Both lanes flagged 7 defects (untracked Git-ignored containment bypass, `0o500` state-dir `chmod` overwrite, `..` in nonexistent `state_dir`, relative env vars vs daemon CWD, non-UTF-8 `save`, blocking `fs` on async workers, missing CSP, test/scaffolding gaps, and missing commit-body verification evidence). Remediated in `3a427b0`.
- **Round 2 (`3a427b0`, `--diff 51217a8`):** Flagged symlink + `..` traversal before canonicalization, sync `WorktreeRoot::new` in `git.rs`, and `load_record_file` error tests. Remediated in `ddee0a1`.
- **Round 3 (`ddee0a1`, `--diff 3a427b0`):** `spec-qualification` returned **`VERIFIED`** (5/5 pillars PASS); `code-review-and-quality` flagged leaf symlink bypass on `<symlink>/`, `<symlink>/.`, and `<nonexistent>/../<symlink>`. Remediated in `b53b510` (plus `is_authorized_member` deduplication).
- **Round 4 (`b53b510`, `--diff ddee0a1`):**
  - `code-review-and-quality`: **`APPROVED`** (`0 Critical, 0 Required, 0 Optional/Nit`)
  - `spec-qualification`: **`VERIFIED`** (`5/5 pillars PASS, 0 findings`)

## Builder Verification Receipt (`b53b510`)

- `cargo fmt --check`: exit `0`
- `cargo test --locked`: exit `0` (`304` lib, `9` bin, `12` cli, `0` doc-tests; `0 failed`, `0 ignored`)
- `cargo clippy --locked --all-targets --all-features -- -D warnings`: exit `0` (0 warnings)
- `cargo package --locked --allow-dirty`: exit `0` (`121 files, 5.1MiB`; pre-existing crates.io yanked advisory for `pin-project-lite v0.2.17` untouched)
