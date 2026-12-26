---
type: "Execution Plan"
title: "Fix Harness Runtime Findings (Favicon 401, Reload 409 Race, Sidebar Path Wrapping)"
description: "Surgical PB-3 execution brief fixing unauthenticated /favicon.ico 401 responses, the Switch Review Context transient 409 SSE race, and mid-extension sidebar path wrapping, then tightening scripts/verify-lens.mjs to fail on any 401/409/console error."
id: "EXEC-FIX-HARNESS-FINDINGS"
status: "draft"
tags: [execution, fix, pb-3, review-workbench, verification-harness]
generated: { by: "agent/thinker", at: "2026-12-26T15:00:00+08:00" }
---

# Fix Harness Runtime Findings (`fix/harness-runtime-findings`)

Resolve the 3 live runtime/visual findings caught by `scripts/verify-lens.mjs` and tighten the harness to fail on any unexpected `401`/`409`/`console.error`/`pageerror`.

## Tasks

### 1. Inline Empty Favicon (`src/viewer/page.rs` & `src/review/page.rs`)
- Add `<link rel="icon" href="data:,">` inside `<head>` in:
  - `src/viewer/page.rs` (`page()` and `source_shell()`).
  - `src/review/page.rs` (`render_workbench_shell()`).
- Add unit test assertions verifying `<link rel="icon" href="data:,">` in `src/viewer/page.rs` and `src/review/routes_tests/diagrams_and_assets.rs`.

### 2. Fix `Switch Review Context` Transient `HTTP 409` Race (`src/viewer/assets/review.js`)
- Track `let reloadInFlight = false;` inside `init()` and guard `reloadContext()` with `reloadInFlight = true; try { ... } finally { reloadInFlight = false; }`.
- Extract `async function handleStateSynced()` for the `state_synced` branch in `handleSseEvent`:
  - Return early if `reloadInFlight`.
  - `await loadSidebar()` **first** so `applySidebarData()` detects `branchChanged` and clears `activePath` before any view request fires.
  - Only after `loadSidebar()` settles, run `refreshSectionStatusesInPlace().catch(() => { return; })` and `refreshCommentsSafe()`.
- In `tests/browser/review.spec.mjs` (`branch_switch_mid_session_then_shows_sticky_banner_and_switches_context_on_reload`), assert zero HTTP `409` responses occur while clicking **Switch Review Context**.

### 3. Clean Sidebar Path Wrapping (`src/viewer/assets/review.css` & `src/viewer/assets/review.js`)
- In `src/viewer/assets/review.css`:
  - Widen `.review-shell` sidebar track from `minmax(250px, 310px)` to `minmax(280px, 340px)`.
  - Change `.review-file-name` from `overflow-wrap: anywhere` to `overflow-wrap: break-word`.
- In `src/viewer/assets/review.js` (`renderGroup`):
  - Render sidebar file names with `<wbr>` after each `/` using safe DOM nodes (`document.createTextNode` + `document.createElement('wbr')` — never `innerHTML`) so long paths break cleanly at `/` boundaries instead of mid-extension (`auth.` / `md`).

### 4. Tighten `scripts/verify-lens.mjs`
- Remove the temporary `favicon401s` and `contextReload409s` exemptions so **any** `console.error`, `pageerror`, or unexpected `401`/`409` response fails the harness loudly.

## Constraints
- **Zero edits to `docs/`**.
- **Zero function-body comments** in Rust or JS.
- **Explicit `git add` paths only** (never `git add .` or `-A`).
- Enduring domain names only.

## Mandatory Verification (Before Commit)
1. `cargo fmt --check`
2. `cargo test --locked`
3. `cargo clippy --locked --all-targets --all-features -- -D warnings`
4. `node --check src/viewer/assets/review.js scripts/verify-lens.mjs`
5. `npm run test:browser` (**59/59 passed**)
6. `node scripts/verify-lens.mjs prove-all` AND `node scripts/verify-lens.mjs doctor` (**exit `0`, zero `401`, zero `409`, zero `consoleErrors`, zero `pageErrors`, all 22 artifacts verified after teardown** — using a temporary symlink to `/home/ccwu/Projects/lens/node_modules` removed on exit via `trap`).
7. Record exact verification counts and `git status --porcelain` in commit message + final stdout report.
