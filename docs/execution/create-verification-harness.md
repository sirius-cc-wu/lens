---
type: "Execution Plan"
title: "Create Lens Verification Harness (scripts/verify-lens.mjs)"
description: "Ephemeral execution brief for implementing scripts/verify-lens.mjs, wiring npm run verify:harness, and proving all 4 Glass Surface Map surfaces end-to-end with persistent screenshots, ARIA snapshots, and proof.json receipts."
id: "EXEC-VERIFY-HARNESS-LENS"
status: "draft"
tags: [execution, verification, harness, gate-3, lens]
generated: { by: "agent/thinker", at: "2026-12-26T14:23:00+08:00" }
---

# Create Lens Verification Harness (`scripts/verify-lens.mjs`)

Read-only Glass Surface Map (do **not** modify `docs/`):
- [README.md](../ui/surface-map/README.md)
- [viewer-document.md](../ui/surface-map/viewer-document.md)
- [review-workbench.md](../ui/surface-map/review-workbench.md)
- [review-live-updates.md](../ui/surface-map/review-live-updates.md)
- [review-comments-export.md](../ui/surface-map/review-comments-export.md)

## Tasks

1. **Create executable `scripts/verify-lens.mjs`** (`#!/usr/bin/env node`, `chmod +x scripts/verify-lens.mjs`) using existing `@playwright/test` (`chromium`, `channel: "chrome"`, `headless: true`) — **zero new dependencies**.
   - Support subcommands: `doctor`, `prove-viewer`, `prove-workbench`, `prove-live-updates`, `prove-comments`, `prove-all`.
   - Support flags: `--artifacts-dir <dir>` (default: `target/verification/artifacts`), `--binary <path>` (default: `target/debug/lens`; build via `cargo build --locked` if missing).
   - **Full per-run isolation & cleanup (`try/finally`):**
     - Temp sandbox dir with isolated `HOME`, `XDG_RUNTIME_DIR`, `LENS_STATE_DIR`, executable stub `xdg-open` writing opened URLs to a file, local stub PlantUML HTTP server on `127.0.0.1:0` returning SVG, and seeded Git worktree (`main` + `feat` branch with `docs/requirements/auth.md` containing YAML frontmatter, KaTeX, Mermaid, PlantUML, a `<details>` block, and a link to `src/service.rs`; `docs/architecture/flow.puml`; and `src/service.rs`).
     - Stop daemon via `lens stop` with isolated env, close stub server & browser, remove temp sandbox in `finally`. Never kill processes by name (`pkill`/`killall`).
     - Retry `lens review` briefly (up to 20 × 100ms) only when stderr includes `"Lens background service is stopping"`.
   - **Persistent evidence under `<artifacts-dir>/<surface-id>/` (must survive teardown):**
     - `doctor` → `proof.json` (binary check, Playwright/Chrome launch, isolated `lens review` HTTP `200`, `lens stop` exit `0`, sandbox cleanup confirmed).
     - `viewer-document` → `markdown-view.png`, `source-view.png`, `aria-snapshot.yaml`, `proof.json`.
     - `review-workbench` → `docs-markdown.png`, `puml-diagram.png`, `puml-source.png`, `source-view.png`, `aria-snapshot.yaml`, `proof.json`.
     - `review-live-updates` → `update-banner.png`, `after-apply-stay.png`, `branch-freeze-banner.png`, `after-switch-context.png`, `aria-snapshot.yaml`, `proof.json`.
     - `review-comments-export` → `comments-published.png`, `export-modal.png`, `orphaned-panel.png`, `aria-snapshot.yaml`, `proof.json`.
     - Capture screenshots at `1440x900`, `aria-snapshot.yaml` via `await page.locator("body").ariaSnapshot()`, and record exact CLI commands, exit codes, stdout/stderr, HTTP status checks, `consoleErrors`, `pageErrors`, and verified artifact paths/byte sizes in `proof.json`.
   - Fail loudly (non-zero exit) on any `console.error`, `pageerror`, unexpected HTTP status, missing element, or non-zero unexpected CLI exit.
   - Use stable accessible handles (`getByRole`, `getByLabel`, `getByText`) wherever available, falling back to `data-*` selectors (`.review-file-link[data-file-path=...]`, `.review-banner[data-banner-kind=...]`) only where needed.
   - **Zero function-body comments** inside `scripts/verify-lens.mjs`.
2. **Update `package.json`:** Add `"verify:harness": "node scripts/verify-lens.mjs"` to `"scripts"`. Do **not** touch `package-lock.json`, `Cargo.toml`, or `Cargo.lock`.

## Constraints
- **Zero edits to `docs/`** and **zero edits to `src/` or existing `tests/`**.
- Explicit staging only: `git add scripts/verify-lens.mjs package.json` (never `git add .` or `-A`).
- Enduring domain names only.

## Mandatory Verification (Before Commit)
1. `node --check scripts/verify-lens.mjs`
2. Run `node scripts/verify-lens.mjs prove-all` (if `node_modules` is absent in the worktree, temporarily symlink `/home/ccwu/Projects/lens/node_modules` and remove it on exit via `trap`). Confirm exit `0` AND list every file + byte size under `target/verification/artifacts/` after teardown.
3. Run `node scripts/verify-lens.mjs doctor` (confirm exit `0` and `target/verification/artifacts/doctor/proof.json` exists).
4. `cargo fmt --check && cargo test --locked && cargo clippy --locked --all-targets --all-features -- -D warnings`
5. Record exact command results, artifact inventory, and `git status --porcelain` in commit message + final stdout report.
