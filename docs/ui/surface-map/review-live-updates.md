---
type: "Surface Map"
title: "Surface: Live SSE Updates & Branch-Switch Freeze"
description: "Glass Surface Map recipe for non-disruptive worktree_updated sticky banners, Apply & Stay Here preservation, and mid-session branch_changed freeze/context reload."
id: "SURFACE-REVIEW-LIVE-UPDATES"
status: "accepted"
tags: [verification, surface-map, review-workbench, sse, live-updates]
generated: { by: "agent/thinker", at: "2026-12-26T14:23:00+08:00" }
---

# Surface: Live SSE Updates & Branch-Switch Freeze (`review-live-updates`)

## Sub-features
- `RLU-1`: Displays a non-disruptive sticky update banner (`.review-banner[data-banner-kind="update"]`) when files change or commits land, without jumping or auto-reloading.
- `RLU-2`: **Apply & Stay Here** refreshes rendered HTML and section statuses while preserving open `<details>`, active section/scroll position, and unsaved draft comment text/focus.
- `RLU-3`: Marks only the modified Markdown section as `Updated` while leaving untouched reviewed sections `Reviewed`.
- `RLU-4`: Freezes writes and shows a sticky branch banner (`.review-banner[data-banner-kind="branch"]`) when `git checkout` switches branches mid-session.
- `RLU-5`: **Switch Review Context** reloads the workbench against the new branch and clears the freeze banner.

## How to get to it (user POV)
1. Open a Markdown file in `lens review`, mark a section reviewed, expand a `<details>` element, and start typing an unsaved draft comment.
2. Modify the Markdown file on disk (or commit on the branch) while keeping the tab open.
3. Observe the sticky update banner, then click **Apply & Stay Here**.
4. Switch branches via `git checkout -b other-branch`, observe the branch-change banner, and click **Switch Review Context**.

## Driving it with `scripts/verify-lens.mjs`
1. Run `node scripts/verify-lens.mjs prove-live-updates` (or `prove-all`).
2. Opens `docs/requirements/auth.md`, marks both Overview and Rules `Reviewed`, opens the rendered `<details class="diagram-source">` block, opens a comment draft textarea on Rules, and types unsaved draft text.
3. Modifies the Rules section on disk, waits for `.review-banner[data-banner-kind="update"]` to become visible, and captures `update-banner.png`.
4. Clicks `getByRole("button", { name: "Apply & Stay Here" })`, verifies the banner clears, Overview remains `Reviewed`, Rules flips to `Updated`, `<details>` stays open, and the unsaved draft text persists, then captures `after-apply-stay.png`.
5. Executes `git checkout -b other-branch`, waits for `.review-banner[data-banner-kind="branch"]`, and captures `branch-freeze-banner.png` and `aria-snapshot.yaml`.
6. Clicks `getByRole("button", { name: "Switch Review Context" })`, verifies `#review-branch` reads `refs/heads/other-branch` and the banner disappears, and captures `after-switch-context.png`.
7. Writes `target/verification/artifacts/review-live-updates/proof.json`.

## Gotchas
- Raw HTML `<details>` in Markdown is escaped by Lens; preservation is exercised using the rendered `<details class="diagram-source">` disclosure block.
- Only previously `reviewed` sections transition to `updated` when edited; mark both Overview and Rules `Reviewed` before modifying Rules.
- `POST /review/context/reload` currently broadcasts SSE before its HTTP response resets client `activePath`/`activeSnapshotId`, which can trigger a transient `HTTP 409` on the old view URL; the harness tracks this separately under `contextReload409s` in `proof.json`.
- The watcher polls every `500ms` with a `250ms`–`1000ms` coalesce window; wait up to `10s` for SSE banners instead of using fixed sleeps.
- `applyLatestUpdate` awaits `refreshCommentsSafe()` before restoring preservation state; verify unsaved draft text *after* the banner clears so assertions test the settled DOM.
- The branch switch test modifies `HEAD` of the temp repo, so keep it strictly inside the per-run isolated worktree.
