---
type: "Architecture Decision"
title: "ADR-030: Strict Vanilla TypeScript Frontend with Checked-In Static Bundles"
description: "Author all frontend modules under web/src/**/*.ts in strict Vanilla TypeScript compiled into checked-in JavaScript bundles under src/viewer/assets/ so Cargo builds remain zero-Node with CI anti-drift enforcement."
id: "ADR-030"
status: "accepted"
date: "2027-01-01"
tags: [architecture, decision, frontend, typescript, build, zero-node]
generated: { by: "agent/thinker", at: "2027-01-01T03:20:00+08:00" }
verified: { by: "process:gate-1", at: "2027-01-01T03:28:00+08:00" }
sources:
  - "../requirements/worktree-deck.md"
  - "https://github.com/sirius-cc-wu/lens/pull/53"
  - "https://github.com/sirius-cc-wu/lens/pull/55"
  - "https://github.com/sirius-cc-wu/lens/pull/56"
---

# ADR-030: Strict Vanilla TypeScript Frontend with Checked-In Static Bundles

## Context

The deck gateway introduces a mobile PWA, live SSE reconciliation, and parameterized `/cards/<id>/...` mounting on top of the existing browser-side review workbench scripts. Hand-maintained untyped JavaScript makes cross-module state contracts and base-path parameterization error-prone, while requiring Node.js during Cargo builds would break pure-Rust `cargo install --path . --locked` installation.

## Decision

1. New deck PWA frontend modules must be authored in strict Vanilla TypeScript (`web/src/**/*.ts`, `strict: true`) with zero frontend framework runtime dependency.
2. `tsc --noEmit` and `esbuild` must compile authored frontend sources into checked-in JavaScript bundles under `src/viewer/assets/` so Rust builds embed text assets via `include_str!` (and binary static assets such as icons via `include_bytes!`) with zero Node.js dependency at `cargo build` or `cargo install --locked` time.
3. Continuous integration must run an anti-drift check verifying checked-in authored JavaScript bundles under `src/viewer/assets/` match the compiled output of `web/src/**/*.ts` (excluding vendored third-party libraries and stylesheets).
4. All authored frontend modules under `web/src/**/*.ts` (viewer, review workbench, and deck PWA) must maintain strict TypeScript compilation and clean modular boundaries so `/cards/<id>/...` parameterization and future UI extensions remain type-checked end-to-end.

## Consequences

- Provides compile-time type checking across deck PWA state, SSE event handling, and review workbench seams without introducing React/Vue/Svelte bundle weight.
- Preserves pure-Rust installation while requiring developers who edit `web/src/**/*.ts` to rebuild and commit the checked-in static bundles.

## Trace

- Affected subsystems: viewer frontend, review workbench frontend assets, deck PWA frontend, CI verification workflow
- Requirements / source: [`REQ-WORKTREE-DECK`](../requirements/worktree-deck.md)
- Implementation evidence: PR #53 (`54234f9`, toolchain and viewer TS migration), PR #55 (`bd9d061`, review workbench TS migration), PR #56 (`1adc843`, modular TS decomposition)
