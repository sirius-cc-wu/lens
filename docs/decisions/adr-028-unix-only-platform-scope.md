---
type: "Architecture Decision"
title: "ADR-028: Scope Lens to Unix Platforms (Linux, WSL, and macOS)"
description: "Drops native Windows support, windows-sys, named-pipe IPC, WirePath::Windows, and Windows CI/release targets in favor of a single Unix platform implementation covering Linux, WSL, and macOS."
id: "ADR-028"
status: "accepted"
date: "2026-12-26"
supersedes: [ADR-013]
tags: [architecture, decision, portability, unix]
generated: { by: "agent/thinker", at: "2026-12-26T00:46:00+08:00" }
---

# ADR-028: Scope Lens to Unix Platforms (Linux, WSL, and macOS)

## Context

Lens previously maintained native Windows support alongside Linux and macOS,
as decided in ADR-013. In practice, development and daily use happen on Linux
and WSL (which compiles and runs Lens as a standard Linux binary and serves
loopback HTTP to the host browser).

Maintaining native Windows added roughly 420 lines of Win32 named-pipe,
process-detachment, and path-encoding code, an external `windows-sys`
dependency, a dedicated Windows CI and release runner, and blind compile risk:
Linux workstations cannot compile or typecheck `#[cfg(windows)]` blocks
locally, so OS, containment, and IPC changes only surfaced Win32 errors after
pushing to GitHub Actions. Upcoming work on the review workbench would have
amplified that tax by requiring new Win32 filesystem ACL and reparse-point
hardening for owner-private state storage and worktree containment.

## Decision

Lens scopes its supported platform target exclusively to Unix systems (Linux,
including WSL, and macOS), superseding ADR-013:

- Enforce Unix-only compilation at the crate root with a compile-time error
  when `cfg(not(unix))` holds.
- Remove the native Windows endpoint module (`src/service/endpoint/windows.rs`),
  the `windows-sys` dependency, Windows-specific error-code checks,
  Windows process-detachment helpers, `WirePath::Windows`, and Windows test
  fixtures.
- Retain the tagged `WirePath::Unix` JSON encoding so protocol version 1
  frames remain wire-compatible with already running Unix background services.
  Incoming frames specifying a non-Unix platform tag fail deserialization as
  malformed JSON.
- Remove the `windows-latest` matrix legs from CI and release workflows and
  reject Windows target triples in release packaging (`scripts/package-release.sh`).
- Keep macOS support because it shares nearly all Unix code paths (Unix-domain
  sockets, `O_NOFOLLOW`, `0700`/`0600` file modes, `libc`, and XDG-compatible
  state handling) with minimal maintenance cost.
- Keep rejecting backslash and drive-prefix links (such as `C:\source\main.rs`)
  in Markdown source-link sanitization so cross-platform documents cannot
  trigger unexpected path parsing on Unix.

Native browser launch continues via `xdg-open` on Linux and `open` on macOS,
falling back to printing the ready loopback URL when no launcher is available.

## Consequences

- **Positive:** Removes roughly 460 lines of Windows-specific code and config,
  drops the `windows-sys` direct dependency, eliminates all Win32 unsafe code,
  and guarantees that local Linux/WSL checks compile the full OS-facing surface
  with zero blind CI iterations.
- **Positive:** Simplifies future review-workbench storage and containment work
  by using standard POSIX primitives (`O_NOFOLLOW`, `fstat`, `0700`/`0600`
  permissions) uniformly across supported platforms.
- **Negative / Trade-off:** Native Windows builds (`x86_64-pc-windows-msvc`)
  and `lens.exe` release archives are no longer supported; Windows users run
  Lens inside WSL instead. If native Windows demand returns later, the removed
  named-pipe implementation remains recoverable from git history.

## Trace

- Supersedes: [ADR-013](adr-013-cross-platform-support.md)
- Related accepted decisions: [ADR-022](adr-022-per-user-background-service.md),
  [ADR-024](adr-024-background-service-stop-command.md)
- Implementation: branch `chore/drop-windows-support`
