---
type: "Architecture Decision"
title: "ADR-029: Review Workbench Isolation, Containment, External JSON Persistence, and Offline Agent Export"
description: "Establishes isolated review sessions over additive ProtocolVersion(1) IPC, subprocess git with single-open O_NOFOLLOW containment, external owner-private atomic JSON state, branch-bound snapshot pinning, and a Draft-to-Published offline export boundary."
id: "ADR-029"
status: "accepted"
date: "2026-12-26"
tags: [architecture, decision, review-workbench, ipc, persistence, security]
generated: { by: "agent/thinker", at: "2026-12-26T15:40:00+08:00" }
verified: { by: "process:gate-1", at: "2026-12-26T15:46:00+08:00" }
---

# ADR-029: Review Workbench Isolation, Containment, External JSON Persistence, and Offline Agent Export

## Context

`lens review` provides a live loopback workbench for inspecting changed Markdown specifications, diagrams, and source files in a local Git worktree while coding agents edit the same checkout. This capability must preserve repository cleanliness (zero state files written into target repos or `.git/`), avoid coupling review state to the single-document viewer, avoid native C or database dependencies, and prevent unfinished human notes from leaking to coding agents.

## Decision

1. **Isolated Review Session & Additive IPC (`D1`):** Lens hosts `lens review` sessions inside the existing per-user background service (`ADR-022`) using additive `ProtocolVersion(1)` `Review` requests carrying the invoking shell's `state_dir_override` and `xdg_state_home` environment paths. Review state, HTTP routes, capability-token auth, SSE event stream, and concurrent `1000ms` shutdown draining (`ADR-024`) remain strictly isolated from `ViewerState`.
2. **Subprocess Git & Single-Open Containment (`D2`):** Lens inspects Git metadata, diffs, and untracked files solely by invoking the `git` CLI via explicit arguments (`-C`, `--`, `-z`, zero shell interpolation, zero native `libgit2` or `gix` dependency). Authorized files (`tracked_paths`, including tracked dotfiles and tracked `.gitignore` matches, or visible non-ignored untracked regular files with no hidden segment) open once without following symlinks (`O_NOFOLLOW` + regular-file `fstat`) and read at most `2,097,152` bytes before NUL/UTF-8 checks. Path traversal, `.git` segments (case-insensitive), symlinks, directories/special files, untracked hidden paths, untracked ignored files, missing non-deleted paths, and unreadable files collapse to uniform `HTTP 404`.
3. **External Owner-Private Atomic JSON Persistence (`D3`):** Lens persists per-worktree, per-branch review state (`schema_version: 1`) as atomic temp-sync-rename JSON files under owner-private (`0700`/`0600`) external state directories resolved strictly in order: `LENS_STATE_DIR` → `$XDG_STATE_HOME/lens/review` → `$HOME/.local/state/lens/review`. Each record is keyed by `sha256(canonical_worktree + "\0" + branch_key)` and guarded by a per-key async mutex. Any resolved path whose canonical location (or nearest existing ancestor) equals or lies inside the worktree or `git-common-dir` is rejected loudly with zero fallback into repository directories and zero SQLite dependency.
4. **Branch-Bound Snapshot Pinning & Offline Published-Only Export (`D4`):** Bounded in-memory snapshot caches (`16` snapshots, `32 MiB`) bind every entry to its `BranchKey` (`Named` full ref vs `HEAD@detached`). Mid-session branch switches freeze writes against the old context (`HTTP 409 branch_changed`). Comments begin in `Draft` and cross the agent boundary only after an explicit `Published` transition; both offline `lens review export` (zero IPC, zero daemon startup) and `GET /review/export` emit `Published` comments exclusively.

## Consequences

- **Guarantees:** Target repositories remain untouched by Lens state; unfinished `Draft` comments never leak to coding agents; concurrent tabs and `lens stop` preserve crash-safe atomic writes without corrupting JSON; older daemons unable to decode `Review` requests fail cleanly with a `lens stop` hint.
- **Accepted Trade-offs:** Runtime requires a local `git` CLI binary; external JSON state is single-user, local-only, and non-collaborative; upgrading across the additive `Review` IPC extension requires stopping an older daemon once (`lens stop`).
- **Binding Invariants:**
  - `I1`: Review routes and state must not share mutable state with `ViewerState`; every HTTP request (including embedded assets and unknown fallback paths) and every SSE stream requires constant-time token verification (`HTTP 401` before file, cache, or store access).
  - `I2`: Persistence must never write inside the target worktree or `git-common-dir`, and must fail loudly on corrupt JSON or unsecurable permissions.
  - `I3`: Snapshot-pinned mutations and diagram lookups must validate both `snapshot_id` presence and matching `BranchKey`, returning `HTTP 409` on mismatch without substituting head.
  - `I4`: `Draft` comments must never appear in `lens review export` or `GET /review/export` output under any flag combination.

## Trace

- Affected subsystems: review workbench, background viewer service IPC, viewer capability injection, CLI routing
- Requirements: [`REQ-REVIEW-WORKBENCH`](../requirements/review-workbench.md)
