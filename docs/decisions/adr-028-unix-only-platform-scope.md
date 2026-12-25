---
type: "Architecture Decision"
title: "ADR-028: Scope Lens to Unix Platforms, Direct URL Output, and Unix Release Archives"
description: "Scopes Lens to Unix platforms (Linux, WSL, and macOS), outputs authenticated loopback URLs directly to stdout, and defines the Unix release archive and CI/release automation contract."
id: "ADR-028"
status: "accepted"
date: "2026-12-26"
supersedes: ["ADR-010", "ADR-013", "ADR-014"]
tags: [architecture, decision, portability, unix, packaging, release]
generated: { by: "agent/thinker", at: "2026-12-26T01:16:00+08:00" }
verified: { by: "process:gate-1", at: "2026-12-26T01:27:00+08:00" }
---

# ADR-028: Scope Lens to Unix Platforms, Direct URL Output, and Unix Release Archives

## Context

Lens is developed and operated on Linux and WSL, where WSL compiles and runs
Lens as a standard Linux binary serving loopback HTTP to the host browser.
Supporting native Windows imposes Win32 FFI, separate named-pipe IPC, and
blind CI verification failures on Linux workstations without serving an active
workflow. Keeping macOS alongside Linux preserves a single Unix codebase
covering Unix-domain sockets, POSIX filesystem semantics, and standard file
permissions. Release packaging and tagged automation need one coherent Unix
contract so workflows reuse a single packager without publishing partial
releases.

## Decision

1. **Unix-only compile-time scope:** Lens targets Unix platforms only (Linux,
   including WSL, and macOS) and enforces `cfg(unix)` with a compile-time error
   at the crate root.
2. **Direct loopback URL output:** Lens prints the ready authenticated loopback
   URL directly to `stdout` and returns without spawning OS-specific browser
   launchers.
3. **Unix IPC path framing:** Local IPC retains tagged `WirePath::Unix`
   encoding for `ProtocolVersion(1)` compatibility and rejects non-Unix
   platform tags during deserialization.
4. **Unix release packaging and tagged automation:**
   - `scripts/package-release.sh` accepts Linux (`*-linux-*`) and macOS
     (`*-apple-darwin`) Rust target triples, defaults to the host target,
     accepts `--target` and `--output`, runs `cargo build --locked --release --target`,
     and writes `lens-<version>-<target>.tar.gz` plus a sibling `.sha256`
     checksum (`sha256sum` or `shasum -a 256`). Each archive contains one
     target-named directory with `lens` (`0755`), `README.md`, and `LICENSE`.
     It exits `2` on unsupported targets (including Windows and non-Linux/non-macOS
     Unix targets) and exits `1` when refusing to overwrite existing artifacts.
     `scripts/package-linux-release.sh` remains as a compatibility wrapper.
   - GitHub Actions runs formatting, tests, Clippy, package verification, and
     the headless-browser suite on pull requests and pushes to `main`. A `v*`
     tag triggers native builds on the three supported runner targets
     (`x86_64-unknown-linux-gnu`, `aarch64-unknown-linux-gnu`, and
     `x86_64-apple-darwin`) by invoking `scripts/package-release.sh`, verifies
     the tag matches the `Cargo.toml` package version, and publishes a GitHub
     Release only after every matrix job succeeds.

## Consequences

- Every supported build compiles and exercises the full OS-facing surface
  (Unix-domain sockets, `O_NOFOLLOW`, `fstat`, and POSIX permissions) locally
  on Linux/WSL and in CI on Linux and macOS.
- Windows users run Lens inside WSL and open the printed loopback URL directly;
  native Windows builds and `lens.exe` archives are out of scope.
- A failed native package job blocks release publication rather than publishing
  partial artifacts.
- Unix-only compilation and direct `stdout` URL output apply globally across
  Lens; any Windows named-pipe or OS browser-launcher clauses in existing
  background-service records remain inactive while their core IPC and stop
  lifecycles stay active.

## Trace

- Affected subsystems: background viewer service, CLI entrypoint, release
  packaging, release automation
- Requirements: [quality-constraints](../requirements/quality-constraints.md),
  [background-viewer-service](../requirements/background-viewer-service.md)
