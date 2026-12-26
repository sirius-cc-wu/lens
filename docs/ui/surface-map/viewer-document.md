---
type: "Surface Map"
title: "Surface: Standard Document & Source Viewer"
description: "Glass Surface Map recipe for lens <target> Markdown rendering (frontmatter, KaTeX, Mermaid, PlantUML), relative links, and line-numbered source viewing."
id: "SURFACE-VIEWER-DOCUMENT"
status: "accepted"
tags: [verification, surface-map, viewer, markdown, source]
generated: { by: "agent/thinker", at: "2026-12-26T14:23:00+08:00" }
---

# Surface: Standard Document & Source Viewer (`viewer-document`)

## Sub-features
- `VD-1`: Renders Markdown with YAML frontmatter metadata, headings, tables, and lists at `/` with capability token auth.
- `VD-2`: Renders KaTeX math formulas (`$...$`, `$$...$$`), strict-mode Mermaid diagrams with standalone SVG link, and PlantUML diagrams via `LENS_PLANTUML_SERVER`.
- `VD-3`: Navigates relative links to sibling Markdown documents and line-numbered source files (`/source/*`) with `← Documentation` return link.
- `VD-4`: Serves shared `/document-content.css` and `/viewer-media.js` with zero `console.error` or `pageerror` events.

## How to get to it (user POV)
1. Run `lens <path-to-markdown-or-dir>` (with optional `LENS_PLANTUML_SERVER`).
2. Lens starts the per-user background service and opens `http://127.0.0.1:<port>/?token=<token>` in the browser.
3. Click a relative link to a source file (e.g., `src/service.rs`) to switch to the line-numbered source view, then click `← Documentation` to return.

## Driving it with `scripts/verify-lens.mjs`
1. Run `node scripts/verify-lens.mjs prove-viewer` (or `prove-all`).
2. Harness opens the seeded `docs/requirements/auth.md` containing frontmatter, KaTeX, Mermaid, PlantUML, and a link to `src/service.rs`.
3. Captures `markdown-view.png` (`1440x900`) and `aria-snapshot.yaml` after KaTeX, Mermaid SVG, and PlantUML image finish rendering.
4. Clicks the `src/service.rs` link, waits for `.source-table` line numbers to render, and captures `source-view.png` (`1440x900`).
5. Records HTTP statuses, console/page errors (`0`), CLI exit codes, and verified artifact paths/sizes in `target/verification/artifacts/viewer-document/proof.json`.

## Gotchas
- Unauthenticated requests to `/`, `/app.js`, `/viewer-media.js`, and `/document-content.css` return `HTTP 401`; always preserve `?token=<token>`.
- Wait for Mermaid SVGs (`svg` inside `.mermaid-target`) and PlantUML `<img>` `complete && naturalWidth > 0` before screenshotting so captures do not show loading placeholders.
- Always run `lens stop` in the isolated sandbox so subsequent runs do not connect to a stale daemon.
