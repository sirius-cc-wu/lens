---
type: "Surface Map"
title: "Lens Glass Surface Map"
description: "Index of agent-drivable Lens user surfaces, harness invocation commands, isolation model, and persistent evidence layout for Gate 3 verification."
id: "SURFACE-MAP-INDEX"
status: "accepted"
tags: [verification, surface-map, gate-3, lens]
generated: { by: "agent/thinker", at: "2026-12-26T14:23:00+08:00" }
---

# Lens Glass Surface Map

This surface map guides autonomous agents driving `lens` and `lens review` through [`scripts/verify-lens.mjs`](../../../scripts/verify-lens.mjs) (backed by headless Chromium via `@playwright/test`).

## Mapped Surfaces

| Surface ID | File | Subcommand | What It Proves |
| :--- | :--- | :--- | :--- |
| `viewer-document` | [viewer-document.md](viewer-document.md) | `prove-viewer` | Standard `lens <target>` Markdown, KaTeX, Mermaid, PlantUML, and source viewer |
| `review-workbench` | [review-workbench.md](review-workbench.md) | `prove-workbench` | `lens review` Docs-first sidebar, native views, `.puml` Diagram/Source toggle, `Mark Reviewed` |
| `review-live-updates` | [review-live-updates.md](review-live-updates.md) | `prove-live-updates` | SSE `worktree_updated` banner, `Apply & Stay Here` preservation, `branch_changed` freeze & reload |
| `review-comments-export` | [review-comments-export.md](review-comments-export.md) | `prove-comments` | Anchored comment CRUD, Draft → Publish, orphan panel, Export modal, offline CLI export, `lens stop` |

## Harness Commands

```bash
node scripts/verify-lens.mjs doctor
node scripts/verify-lens.mjs prove-viewer
node scripts/verify-lens.mjs prove-workbench
node scripts/verify-lens.mjs prove-live-updates
node scripts/verify-lens.mjs prove-comments
node scripts/verify-lens.mjs prove-all

npm run verify:harness -- prove-all
```

Optional flags:
- `--artifacts-dir <dir>` (default: `target/verification/artifacts`)
- `--binary <path>` (default: `target/debug/lens`; runs `cargo build --locked` if absent)

## Isolation & Evidence Model

- Every command runs in a fresh temporary sandbox with isolated `HOME`, `XDG_RUNTIME_DIR`, `LENS_STATE_DIR`, a stub `xdg-open` script capturing the opened loopback URL, a local stub PlantUML server bound to `127.0.0.1:0`, and a seeded Git worktree (`main` + feature branch).
- Teardown stops only the isolated `lens stop` daemon, closes the stub server and browser, and deletes the temporary sandbox inside `try/finally` (never killing processes by name).
- Evidence survives teardown under `target/verification/artifacts/<surface-id>/`:
  - `*.png` — `1440x900` visual screenshots of key states
  - `aria-snapshot.yaml` — Playwright `ariaSnapshot()` accessibility tree
  - `proof.json` — CLI invocations, exit codes, stdout/stderr, HTTP checks, `console.error`/`pageerror` counts, and verified artifact sizes (Chromium's automatic unauthenticated `/favicon.ico` `401` responses are tracked separately in `favicon401s`; all other errors fail the run)
