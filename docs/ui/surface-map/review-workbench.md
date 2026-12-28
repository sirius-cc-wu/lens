---
type: "Surface Map"
title: "Surface: Review Workbench & Section Tracking"
description: "Glass Surface Map recipe for lens review Docs-first sidebar grouping, native Markdown/PlantUML/source rendering, and per-section Mark Reviewed state."
id: "SURFACE-REVIEW-WORKBENCH"
status: "accepted"
tags: [verification, surface-map, review-workbench, sidebar, sections]
generated: { by: "agent/thinker", at: "2026-12-26T14:23:00+08:00" }
---

# Surface: Review Workbench & Section Tracking (`review-workbench`)

## Sub-features
- `RW-1`: Displays the Docs-first sidebar grouping changed files into **Specs & Docs** above **Code & Tests**, along with branch, base ref, and short HEAD SHA.
- `RW-2`: Renders changed Markdown natively with frontmatter, KaTeX, Mermaid, PlantUML, and per-section headers.
- `RW-3`: Renders standalone `.puml` files with accessible `Diagram` and `Source` tabs showing line numbers in source mode.
- `RW-4`: Renders changed code files with line numbers and clickable line-comment triggers.
- `RW-5`: Toggles per-section (`Mark Reviewed` ↔ `Mark Unreviewed` in the section bottom footer) and per-file (`Mark File Reviewed` ↔ `Mark File Unreviewed` in the sticky file header) reviewed status with `aria-pressed`, disabled states on zero-section files and frozen branches, and persistence across navigation; provides sticky `Unreviewed Only` and `Next Unreviewed` controls on Markdown files with at least one section (composing with `Changed Only`, showing an empty-filter notice with `Show All Sections` when zero visible sections remain unreviewed, preserving filter state across `Apply & Stay Here`, resetting on file navigation, and auto-disabling on `#heading` deep-links into hidden `Reviewed` sections), while visually receding `Reviewed` sections and badges relative to crisp `Unreviewed` and `Updated` sections.
- `RW-6`: Adapts cleanly to narrow viewports (`<= 768px`) with a slide-over `Files` drawer, backdrop, close button, and transform-based auto-hiding sticky file header.
- `RW-7`: Highlights Markdown `Changed vs base` and `Added vs base` sections against `merge-base`, provides sticky `Changed Only` and `Next Changed` controls, renders collapsed read-only `Removed sections from base (N)` disclosures, swaps individual changed sections between `Rendered` and single-column unified `Diff` while keeping `Mark Reviewed` and `Add Comment` active, and degrades gracefully to `Base diff unavailable` when the base entry cannot be diffed.
- `RW-8`: Renders single-column unified `Diff` (3 context lines, read-only removed `-` lines, commentable added `+` and context lines) by default on modified and renamed non-Markdown text files (`Code & Tests`, non-Markdown `Specs & Docs`, and standalone `.puml` `Source` mode), provides a segmented `Diff` / `Full File` toggle (hidden on `.puml` `Diagram` tab and omitted on unchanged, zero-textual-change renamed, mode-only, and unavailable-base files), marks changed lines with gutter indicators in `Full File`, auto-switches `#L` deep-links outside visible hunks to `Full File`, and falls back to `Full File` with a non-blocking `Base diff unavailable` notice when the base entry cannot be diffed.
- `RW-9`: Renders PlantUML, Mermaid, and KaTeX display math inline on narrow viewports with horizontal scrolling contained inside `.math-display`/`.katex-display` containers (zero document-level horizontal overflow), marks ready diagrams with passive `data-diagram-ready="1"`, and opens an isolated CSP-compliant fullscreen SVG zoom lightbox (`role="dialog"`, `aria-modal="true"`) on click, `Enter`, or `Space`—reusing loaded PlantUML `<img>` nodes without `/review/diagrams/` re-fetch, cloning Mermaid `<svg>` nodes with namespaced `<defs>` IDs, supporting `+`/`-`/`Reset`/`Close`, pointer drag pan, two-finger pinch zoom, `Escape`/backdrop dismissal with focus restore, portrait ↔ landscape re-fit, and keeping failed renders non-interactive with inline error and source disclosure.

## How to get to it (user POV)
1. Inside a Git worktree on a feature branch (or passing `[PATH]` and optional `--base <REF>`), run `lens review`.
2. Open the loopback URL launched by Lens.
3. Click entries in the **Changed files** sidebar (or open the **Files** drawer on viewports `<= 768px`) to view Markdown specs, standalone `.puml` diagrams, or source code.
4. Click **Source** / **Diagram** tabs on a `.puml` file, **Add Comment** in a section top bar or bottom footer, and **Mark Reviewed** in a section bottom footer.

## Driving it with `scripts/verify-lens.mjs`
1. Run `node scripts/verify-lens.mjs prove-workbench` (or `prove-all`).
2. Harness launches `lens review <repoDir> --base main` in an isolated sandbox and opens the captured URL at `1440x900`.
3. Clicks `.review-file-link[data-file-path="docs/requirements/auth.md"]`, waits for KaTeX/Mermaid/PlantUML and `.review-section`, clicks `getByRole("button", { name: "Mark Reviewed" })` on the first section, asserts `Reviewed` state, and captures `docs-markdown.png` and `aria-snapshot.yaml`.
4. Clicks `.review-file-link[data-file-path="docs/architecture/flow.puml"]`, verifies `getByRole("tab", { name: "Diagram" })` is selected, captures `puml-diagram.png`, clicks `getByRole("tab", { name: "Source" })`, verifies source lines appear, and captures `puml-source.png`.
5. Clicks `.review-file-link[data-file-path="src/service.rs"]`, verifies line-numbered table renders, and captures `source-view.png`.
6. Writes `target/verification/artifacts/review-workbench/proof.json`.

## Gotchas
- Standalone `.puml` tabs depend on `/viewer-media.js` loading before `/review.js`; wait for the Diagram image to complete before capturing `puml-diagram.png`.
- Sidebar links have no globally unique accessible name when filenames repeat across directories; prefer `.review-file-link[data-file-path="..."]` when selecting a specific repo-relative path.
- Ensure `lens stop` completes cleanly in `finally`.
