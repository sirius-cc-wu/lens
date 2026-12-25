---
type: "Architecture Decision"
title: "ADR-028: Scope Lens to Unix Platforms and Unix Release Archives"
description: "Supersedes ADR-013: scopes Lens to Unix (Linux, WSL, and macOS), outputs loopback URLs directly to stdout, and defines the Unix release archive contract."
id: "ADR-028"
status: "accepted"
date: "2026-12-26"
supersedes: [ADR-013]
tags: [architecture, decision, portability, unix, packaging]
generated: { by: "agent/thinker", at: "2026-12-26T01:07:00+08:00" }
---

# ADR-028: Scope Lens to Unix Platforms and Unix Release Archives

## Context

ADR-013 targeted Linux, macOS, and Windows for native browser launching and
release packaging. Native browser launching was already retired in commit
`b847d68` in favor of printing loopback URLs to `stdout`. Maintaining native
Windows on a Linux/WSL-developed project adds Win32 FFI and blind CI failures
with no active native-Windows workflow (WSL runs the Linux binary).

## Decision

Lens targets Unix platforms only (Linux, including WSL, and macOS), enforcing
`cfg(unix)` at compile time:

- **URL output:** Print the authenticated loopback URL to `stdout` without
  spawning OS-specific browser launchers.
- **IPC paths:** Retain tagged `WirePath::Unix` framing for `ProtocolVersion(1)`
  compatibility and reject non-Unix platform tags on decode.
- **Release archives:** `scripts/package-release.sh` builds target-named
  `.tar.gz` archives and `.sha256` checksums on native Linux (`x86_64`,
  `aarch64`) and macOS (`x86_64`) runners containing `lens` (`0755`),
  `README.md`, and `LICENSE`, refusing to overwrite existing files and exiting
  `2` on unsupported targets. `scripts/package-linux-release.sh` stays as a
  compatibility wrapper.

## Consequences

- Removes Windows-specific code, `windows-sys`, and the `windows-latest`
  CI/release runner; local Linux/WSL checks compile the full OS surface.
- Native Windows (`x86_64-pc-windows-msvc`) and `lens.exe` archives are no
  longer supported; Windows users run Lens under WSL.
- Future features (such as `review-workbench`) rely solely on POSIX primitives.

## Trace

- Supersedes: [ADR-013](adr-013-cross-platform-support.md)
- Related: [ADR-010](adr-010-linux-binary-release-artifacts.md),
  [ADR-022](adr-022-per-user-background-service.md)
