---
type: "Architecture Decision"
title: "ADR-030: Strict Vanilla TypeScript Frontend with Checked-In Static Bundles"
description: "Author new deck PWA frontend code in strict Vanilla TypeScript compiled into checked-in static bundles under src/viewer/assets/ so Rust builds stay zero-Node, migrating review scripts before card-mount parameterization."
id: "ADR-030"
status: "draft"
date: "2026-12-28"
tags: [architecture, decision, frontend, typescript, build, zero-node]
generated: { by: "agent/thinker", at: "2026-12-28T19:20:00+08:00" }
---

# ADR-030: Strict Vanilla TypeScript Frontend with Checked-In Static Bundles

## Context

The deck gateway introduces a mobile PWA, live SSE reconciliation, and parameterized `/cards/<id>/...` mounting on top of the existing browser-side review workbench scripts. Hand-maintained untyped JavaScript makes cross-module state contracts and base-path parameterization error-prone, while requiring Node.js during Cargo builds would break pure-Rust `cargo install --path . --locked` installation.

## Decision

1. New deck PWA frontend modules must be authored in strict Vanilla TypeScript (`web/src/**/*.ts`, `strict: true`) with zero frontend framework runtime dependency.
2. `tsc --noEmit` and `esbuild` must compile frontend sources into checked-in static bundles under `src/viewer/assets/` so Rust builds embed assets solely via `include_str!` with zero Node.js dependency at `cargo build` or `cargo install --locked` time.
3. Continuous integration must run an anti-drift check verifying checked-in bundles under `src/viewer/assets/` match the compiled output of `web/src/**/*.ts`.
4. Existing review workbench JavaScript modules must migrate into strict TypeScript before parameterizing `/cards/<id>/...` base-path routing and cookie authentication.

## Consequences

- Provides compile-time type checking across deck PWA state, SSE event handling, and review workbench seams without introducing React/Vue/Svelte bundle weight.
- Preserves pure-Rust installation while requiring developers who edit `web/src/**/*.ts` to rebuild and commit the checked-in static bundles.

## Trace

- Affected subsystems: deck PWA frontend, review workbench frontend assets, CI verification workflow
- Requirements / source: [`REQ-WORKTREE-DECK`](../requirements/worktree-deck.md)
