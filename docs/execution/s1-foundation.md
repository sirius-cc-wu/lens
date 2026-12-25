---
type: "Execution Plan"
title: "Review Workbench Foundation Brief"
description: "Ephemeral execution brief for the review-workbench foundation slice: CLI routing, additive ProtocolVersion(1) IPC, concurrent stop drain, Git adapter, POSIX containment, and owner-private JSON store."
id: "EXEC-REVIEW-WORKBENCH-S1"
status: "accepted"
tags: [execution, review-workbench, ipc, git, containment, store]
generated: { by: "agent/thinker", at: "2026-12-26T02:50:00+08:00" }
---

# Review Workbench Foundation Brief

Governing specs (read before coding; do not duplicate rules here):
- Requirements: [REQ-REVIEW-WORKBENCH](../requirements/review-workbench.md) (`R1`, `R2`, `R3` containment, `R8`, `R9.4`)
- Architecture: [ARCH-REVIEW-WORKBENCH](../architecture/review-workbench.md) (`A1`, `A2`, `A3`, `A4`, `A7`, `A9`)
- Glossary: [glossary.md](../glossary.md)
- Accepted ADRs: `ADR-002`, `ADR-017`, `ADR-022`, `ADR-024`, `ADR-025`, `ADR-027`, `ADR-028`

## Exact Scope & Target Files

### Modified Existing Files
- `Cargo.toml` / `Cargo.lock`: Add `"process"` and `"sync"` to `tokio = "=1.35.1"`; add exact-pinned pure-Rust `sha2 = "=0.10.8"` (no unrelated `Cargo.lock` bumps).
- `src/source_link.rs`: Promote `read_bounded_bytes_from_file` and `BoundedRead` to `pub(crate)` (zero behavior change).
- `src/viewer/mod.rs`: Promote `generate_session_token` to `pub(crate)` (zero behavior change).
- `src/main.rs` / `src/lib.rs`: Add `lens review [PATH] [--base <REF>]` subcommand preserving `lens [TARGET]`, `--scope`, `stop`, and literal `./review`; reject invalid parent/child flag combinations (e.g., `lens --scope target review`); expose `#[doc(hidden)] pub async fn review`.
- `src/service/protocol.rs`: Add `ReviewRequest` and `ServiceRequest::Review(ReviewRequest)` within `ProtocolVersion(1)` and `MAX_FRAME_BYTES`.
- `src/service/client.rs`: Add `ReviewInvocation::capture` (capturing `LENS_PLANTUML_SERVER`, `LENS_STATE_DIR`, `XDG_STATE_HOME`) and `request_review_workbench`; map unexpected EOF or `MalformedJson` on a `Review` exchange against an older daemon to an actionable `lens stop` hint.
- `src/service/server.rs`: Wrap sessions in `ManagedSession::{Document(ViewerSession), Review(ReviewSession)}`; route `ServiceRequest::Review`; update `ServiceController::stop` to drain all retained sessions concurrently (`futures_util::future::join_all`) within `SHUTDOWN_DRAIN_TIMEOUT` before sending `ServiceResponse::Stopped`, keeping `complete()` stopping late-arriving sessions during `Stopping`.

### New Files (`src/review/`)
- `src/review/mod.rs`: `pub(crate)` ports (`GitPort`, `ReviewStorePort`, `ClockPort`), `SystemClock` (RFC 3339 UTC from `SystemTime`), `ReviewSession` (with `shutdown_watch: watch::Sender<bool>` + `oneshot`), and `start_review_session` serving a minimal token-authenticated loopback router (`?token=` or `X-Lens-Token:`, constant-time compare, `HTTP 401`, `Referrer-Policy: no-referrer`, `Cache-Control: no-store`, `HTTP 200` JSON readiness status on `/`).
- `src/review/types.rs`: `WorktreeRoot`, `BranchKey` (`refs/heads/<branch>` vs `"HEAD@detached"`), `SnapshotId`, `CommitSha`, `CommentId`, `CommentBody`, `SectionKey` (canonical preamble `heading_path: [], occurrence: 0` + compact JSON `section_key_id`), `LineRange`, `Anchor`, `CommentState`, `Severity`, `ReviewComment`, `ReviewRecord` (`schema_version: 1`), `FileStatus`, `ChangedFile`, `MAX_SNIPPET_CHARS = 240`.
- `src/review/git.rs`: `GitCliAdapter` (`GitPort`) using `Command::new("git")` with `-C`, `--`, `-z`; normalize existing readable regular-file `PATH` to its parent dir; enforce `R2` base resolution (loud fail on bad `--base`, dangling `origin/HEAD` fallthrough, qualified refs, `merge-base`); diff via `git diff -z --raw -M <merge_base>` excluding modes `120000`/`160000` (mapping regular-file `T`/`U` to `Modified`); collect `tracked_paths` via `git ls-files -z -s` excluding `120000`/`160000`; filter `git ls-files -z --others --exclude-standard` via `containment`.
- `src/review/containment.rs`: Segment checks (`..`, empty/NUL/backslash/drive-prefix, case-insensitive `.git`), `tracked_paths` allowlist vs visible non-ignored untracked regular file with zero hidden components, single-open `libc::O_NOFOLLOW | libc::O_NONBLOCK` + `fstat` regular-file check, `read_bounded_bytes_from_file(file, 2_097_152)` before NUL/UTF-8 checks, uniform `NotFoundOrUnauthorized`.
- `src/review/store.rs`: `AtomicJsonReviewStore` (`ReviewStorePort`) resolving `state_dir_override` → `xdg_state_home/lens/review` → `$HOME/.local/state/lens/review`, rejecting canonical/nearest-ancestor inside `WorktreeRoot` or `git-common-dir`, enforcing explicit POSIX `0o700` dir / `0o600` file (including pre-existing dirs), key `<sha256(OsStrExt::as_bytes(worktree) + "\0" + branch_key)>.json`, per-key `Arc<tokio::sync::Mutex<()>>`, sibling temp file + `sync_all()` + atomic rename + parent-dir sync, failing loudly on corrupt JSON or unsupported `schema_version`.

## Stage 4 Watchpoints Included in This Slice
- `#3`, `#14`: CLI parser compatibility (`lens [TARGET]`, `--scope`, `stop`, `./review`, rejecting `lens --scope target review`).
- `#5`: Full ref name `refs/heads/<branch>` vs `"HEAD@detached"` collision avoidance.
- `#6`, `#17`: Check every path component for untracked hidden files; reject `.git` case-insensitively (including linked worktree `.git` file).
- `#9`: Dangling `refs/remotes/origin/HEAD` fallthrough + qualified ref lookup.
- `#10`, `#13`: Canonical preamble `{ heading_path: [], occurrence: 0 }`; `MAX_SNIPPET_CHARS = 240`.
- `#15`: Normalize existing readable file `PATH` to its parent dir before `git -C`.
- `#18`: Hash canonical Unix path via `OsStrExt::as_bytes` consistently.
- `#23`: `ServiceController::stop` concurrent `join_all` drain before replying `Stopped`.
- `#25`, `#26`: Combine `O_NOFOLLOW | O_NONBLOCK`; explicit `0o700`/`0o600` + unconditional parent-dir sync.

## Builder Constraints
- **Pure Production API:** Zero `#[cfg(test)]` hooks in `src/review/` or new integration hooks; default constructors delegate through `GitPort`/`ReviewStorePort`/`ClockPort`.
- **Stacked PR Scaffolding Exception:** Any `pub(crate)` item consumed in later slices carries `#[allow(dead_code)] // Scaffolding: consumed in Slice <2|3|4>` and full unit tests.
- **No function-body comments** (except mandatory `// SAFETY:` if unavoidable).
- **Enduring domain naming:** No `Slice 1`, `Phase 1`, or `Task 1` in code/test identifiers.
- **Test hygiene:** Extract shared fixtures/fakes when `>= 3` tests share setup; zero wall-clock sleeps.
- **Docs untouched:** Do not edit or stage any file under `docs/`.

## Verification Commands (All Must Exit `0`)
1. `cargo fmt --check`
2. `cargo test --locked`
3. `cargo clippy --locked --all-targets --all-features -- -D warnings`
4. `cargo package --locked --allow-dirty`
