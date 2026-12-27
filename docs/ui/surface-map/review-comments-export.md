---
type: "Surface Map"
title: "Surface: Anchored Comments, Export & CLI Persistence"
description: "Glass Surface Map recipe for anchored comment CRUD (section/lines/file), Draft-to-Publish safeguard, Orphaned Comments panel, Export modal, offline CLI export, and stop-reopen persistence."
id: "SURFACE-REVIEW-COMMENTS-EXPORT"
status: "accepted"
tags: [verification, surface-map, review-workbench, comments, export]
generated: { by: "agent/thinker", at: "2026-12-26T14:23:00+08:00" }
---

# Surface: Anchored Comments, Export & CLI Persistence (`review-comments-export`)

## Sub-features
- `RCE-1`: Creates `draft` comments anchored to Markdown sections, source lines (single line and Shift+click range), and whole files with severity (`Blocker`, `Question`, `Nit`).
- `RCE-2`: Keeps `draft` comments excluded from `lens review export` until explicitly published via **Publish** or **Publish All Drafts**.
- `RCE-3`: Exports `published` comments in both Markdown and JSON (`schema_version: 1`, with `"resolved"` boolean) from the **Export Review for Agent** UI modal (via `review-export-modal.js`, with an **Include resolved** toggle defaulting unchecked) and offline `lens review export` CLI (with `--include-resolved`).
- `RCE-4`: Detects invalidated anchors after file edits and surfaces unresolved orphaned comments in the **Orphaned Comments** panel and active sidebar `N orphaned` badge across `lens stop` and reopen, leaving the target repo `git status` clean of Lens state files.
- `RCE-5`: Resolves and reopens `published` comments via **Resolve** / **Reopen** buttons (disabled when branch-frozen), collapsing resolved comments (including resolved orphaned comments on deleted sections/files) behind **Show Resolved (N)** while preserving open/closed state across `state_synced` refreshes and excluding resolved orphaned comments from the active sidebar `N orphaned` badge.

## How to get to it (user POV)
1. Open a Markdown file or source file in `lens review`.
2. Click **Add Comment** on a section (or click a source line number; Shift+click a second line for a range), choose severity, type a note, and click **Save Draft**.
3. Click **Publish All Drafts** (or **Publish** on one comment) when ready for coding agents.
4. Click **Resolve** on a `published` comment to collapse it behind **Show Resolved (N)** (or **Reopen** inside that panel to restore it to the active view and active sidebar `N orphaned` badge if orphaned).
5. Click **Export Review for Agent** to preview/copy Markdown or JSON (optionally checking **Include resolved**), or run `lens review export --json` / `--markdown` (with optional `--include-resolved`) offline in a terminal.
6. Edit the commented source line on disk, click **Apply & Stay Here**, and confirm unresolved orphaned comments move into **Orphaned Comments**.

## Driving it with `scripts/verify-lens.mjs`
1. Run `node scripts/verify-lens.mjs prove-comments` (or `prove-all`).
2. Creates a `Blocker` draft comment on a Markdown section and a `Question` draft comment on line `2` of `src/service.rs`; verifies offline `lens review export --json` initially returns `0` published comments.
3. Clicks `getByRole("button", { name: "Publish All Drafts" })`, verifies published badges render, and captures `comments-published.png`.
4. Clicks **Resolve** on the line comment card, verifies **Show Resolved (1)** appears, confirms offline `lens review export --json` returns `1` comment while `lens review export --json --include-resolved` returns `2`.
5. Opens the export modal (`getByRole("button", { name: "Export Review" })`), checks **Include resolved** defaults unchecked (excluding the resolved comment) and checking it restores both comments in the preview, captures `export-modal.png` and `aria-snapshot.yaml`, closes the modal, expands **Show Resolved (1)**, and clicks **Reopen**.
6. Runs offline `lens review export --json` and `lens review export --markdown`, recording exact CLI stdout/exit codes and asserting `schema_version === 1` and both published comments.
7. Modifies line `2` of `src/service.rs`, waits for the update banner, clicks `Apply & Stay Here`, verifies `.review-orphaned-panel` appears, captures `orphaned-panel.png`, runs `lens stop` + reopens `lens review` (retrying briefly if `"Lens background service is stopping"`), confirms the orphaned comment persists, and verifies `git status --porcelain` contains only `M src/service.rs`.
8. Writes `target/verification/artifacts/review-comments-export/proof.json`.

## Gotchas
- Review state is stored strictly under `LENS_STATE_DIR` (outside the Git worktree); `git status --porcelain` must never show Lens metadata files.
- Reopening `lens review` immediately after `lens stop` can briefly hit `"Lens background service is stopping"` while an open SSE stream drains within `1000ms`; retry with a short bounded loop solely for that stderr message.
- `lens review export` runs offline with zero IPC and must work even after `lens stop`.
