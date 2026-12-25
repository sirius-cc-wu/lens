---
type: "Architecture Decision"
title: "ADR-028: Scope Lens to Unix Platforms, Direct URL Output, and Unix Release Archives"
description: "Fully supersedes ADR-013: scopes Lens to Unix (Linux, WSL, and macOS), retires native browser launching in favor of printing loopback URLs to stdout, and defines the Unix-only release archive contract."
id: "ADR-028"
status: "accepted"
date: "2026-12-26"
supersedes: [ADR-013]
tags: [architecture, decision, portability, unix, packaging]
generated: { by: "agent/thinker", at: "2026-12-26T00:55:00+08:00" }
---

# ADR-028: Scope Lens to Unix Platforms, Direct URL Output, and Unix Release Archives

## Context

ADR-013 previously defined two cross-platform contracts across Linux, macOS,
and Windows: native browser-launch command spawning (`xdg-open`, `open`, and
`cmd /C start`) and native target-named release archives (`lens` and
`lens.exe`).

Two shifts invalidated ADR-013:

1. Commit `b847d68` removed `src/browser.rs` and retired OS-specific browser
   spawning entirely; Lens now prints the authenticated loopback URL directly
   to `stdout`.
2. Development and daily use happen on Linux and WSL (which compiles and runs
   Lens as a standard Linux binary and serves loopback HTTP to the host
   browser). Maintaining native Windows added roughly 420 lines of Win32
   named-pipe, process-detachment, and path-encoding code, the `windows-sys`
   dependency, a dedicated `windows-latest` CI/release runner, and blind
   compile risk because Linux workstations cannot typecheck `#[cfg(windows)]`
   blocks locally. Upcoming review-workbench storage and containment work would
   have amplified that tax with new Win32 ACL and reparse-point FFI.

This decision fully replaces ADR-013 so readers do not need ADR-013 for any
active portability, URL-output, or release-packaging rule.

## Decision

1. **Unix-Only Target Scope (Linux, WSL, and macOS):**
   - Enforce Unix-only compilation at the crate root with a compile-time error
     when `cfg(not(unix))` holds.
   - Remove the native Windows endpoint module
     (`src/service/endpoint/windows.rs`), the `windows-sys` dependency, Win32
     error-code checks, Windows process-detachment helpers,
     `WirePath::Windows`, `ProtocolError::WrongPathEncoding`, Windows test
     fixtures, and `windows-latest` CI/release matrix entries.
   - Retain the tagged `WirePath::Unix` JSON encoding so protocol version 1
     frames remain wire-compatible with already running Unix background
     services. Incoming frames specifying a non-Unix platform tag fail
     deserialization as malformed JSON.
   - Keep macOS support because it shares nearly all Unix code paths
     (Unix-domain sockets, `O_NOFOLLOW`, `0700`/`0600` file modes, `libc`, and
     XDG-compatible state storage) with minimal maintenance cost.
   - Keep rejecting backslash and drive-prefix links (such as
     `C:\source\main.rs`) in Markdown source-link sanitization so cross-platform
     documents cannot trigger unexpected path parsing on Unix.

2. **Direct Loopback URL Output (No Native Browser Launcher):**
   - Print the ready authenticated loopback URL directly to `stdout` and return
     without spawning OS-specific browser commands (`xdg-open`, `open`, or
     `cmd /C start`).

3. **Unix Release Archive Packaging Contract:**
   - `scripts/package-release.sh` builds target-named archives
     (`lens-<version>-<target>.tar.gz`) and matching `.sha256` checksums on
     native Linux (`x86_64-unknown-linux-gnu`, `aarch64-unknown-linux-gnu`) and
     macOS (`x86_64-apple-darwin`) runners.
   - Each archive contains the executable `lens` binary (`chmod 755`),
     `README.md`, and `LICENSE`. Packaging refuses to overwrite existing
     archives or checksums.
   - Unsupported targets, including Windows triples, exit with status code `2`.
   - `scripts/package-linux-release.sh` remains as a compatibility wrapper
     around `scripts/package-release.sh`.

## Consequences

- **Positive:** Fully self-contained supersession of ADR-013 across target
  scope, URL output, and release packaging; removes roughly 460 lines of
  Windows code/config, drops `windows-sys`, eliminates Win32 unsafe code, and
  ensures local Linux/WSL checks compile the complete OS-facing surface.
- **Positive:** Simplifies future review-workbench storage and containment work
  by relying uniformly on POSIX primitives (`O_NOFOLLOW`, `fstat`,
  `0700`/`0600` permissions).
- **Negative / Trade-off:** Native Windows builds (`x86_64-pc-windows-msvc`),
  `lens.exe` archives, and automatic browser launching are no longer supported;
  Windows users run Lens inside WSL and open the printed loopback URL directly.
  The removed named-pipe code remains recoverable from git history if needed.

## Trace

- Supersedes: [ADR-013](adr-013-cross-platform-support.md)
- Related accepted decisions: [ADR-010](adr-010-linux-binary-release-artifacts.md),
  [ADR-022](adr-022-per-user-background-service.md),
  [ADR-024](adr-024-background-service-stop-command.md)
- Implementation: branch `chore/drop-windows-support` (browser launcher
  removal landed previously in commit `b847d68`)
