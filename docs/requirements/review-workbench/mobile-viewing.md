---
type: "Feature Specification"
title: "Review Workbench Mobile Viewing and Diagram Zoom"
description: "Prescriptive black-box requirements for responsive mobile layout, slide-over navigation drawer, auto-hiding header, inline diagrams with horizontal math scrolling, and fullscreen SVG zoom lightbox in lens review."
id: "REQ-REVIEW-MOBILE-VIEWING"
status: "accepted"
verified: { by: "human:sirius", at: "2026-12-28" }
tags: [requirements, specification, review-workbench, mobile, responsive, diagrams, accessibility]
generated: { by: "agent/thinker", at: "2026-12-27T22:05:00+08:00" }
---

# Review Workbench Mobile Viewing and Diagram Zoom

Provenance: [`PROP-AGENT-PUSHED-CARD-INBOX`](../../proposals/agent-pushed-card-inbox-and-mobile-pwa.md) · [`REQ-REVIEW-WORKBENCH`](../review-workbench.md)

## 1. Scope & Terms

This companion specification defines how `lens review` adapts cleanly to narrow phone viewports without dropping rendered diagrams, navigation, section review controls, or comment workflows.

- **Narrow viewport:** Viewport width `<= 768px` (phones in portrait and narrow split-screen windows).
- **Desktop viewport:** Viewport width `> 768px` (keeps the persistent two-column layout unchanged).
- **Diagram lightbox:** An accessible fullscreen overlay displaying a rendered Scalable Vector Graphics (`SVG`) diagram with zoom and pan controls.

## 2. Prescriptive Rules & Example Mapping

### R12: Responsive Layout, Sticky Header, Slide-Over Drawer & Section Controls

On narrow viewports (`<= 768px`), Lens must replace the persistent changed-file sidebar with a slide-over **Changed files** drawer so the document occupies the full viewport width with zero horizontal page overflow (outside intentionally scrollable tables, code blocks, or equations).

- **Accessible drawer controls:** Lens must show a **`Files`** toggle button with `aria-expanded` (`"true"`/`"false"`) and `aria-controls` referencing the drawer. Opening the drawer must show the complete Docs-first sidebar (`R3`), a visible backdrop, and a close control. The drawer must close automatically upon selecting a file, pressing `Escape`, or tapping the backdrop, restoring focus appropriately.
- **Sticky file header (desktop pinned, mobile auto-hiding):** The file header bar (carrying file path, status, and file-level controls such as `Changed Only`, `Next Changed`, `Unreviewed Only`, `Next Unreviewed`, `Diff`/`Full File`, and `Mark File Reviewed`) must remain sticky at the top of the document pane while scrolling—stacking cleanly with any sticky update/branch-change banner (`R4`, `R9.2`) without overlapping it, and offsetting section/line scroll targets so headings and `#L` lines are never obscured beneath it. On narrow viewports (`<= 768px`), scrolling downward past `48px` must smoothly hide the sticky file header bar to maximize reading room; scrolling upward, returning to the top of the document, opening the drawer, focusing any comment or input editor, or displaying a sticky update/branch-change banner (`R4`, `R9.2`) must immediately restore it without shifting the reader's visible text position.
- **Markdown section top bar & bottom footer (desktop and mobile):** Each Markdown section (`R5`) must present its status badges (`Unreviewed`/`Reviewed`/`Updated`, plus `Added vs base`/`Changed vs base` from `R10`), per-section **`Diff`/`Rendered`** toggle (when eligible under `R10`), and an **`Add Comment`** button in its top bar, and must present a bottom footer directly above the section's inline comment thread and draft editor containing **`Add Comment`** and **`Mark Reviewed` / `Mark Unreviewed`** (`R5`, disabled when branch-frozen per `R9.2`). Both the top bar and bottom footer must remain present in both `Rendered` and `Diff` modes (`R10`), and activating either **`Add Comment`** button must open, scroll into view if off-screen, and focus the section's single shared draft editor at the bottom of that section without creating duplicate editors (both buttons disabled when branch-frozen per `R6`).
- **Desktop layout (`> 768px`):** On desktop viewports (`> 768px`), the persistent two-column sidebar must remain unchanged (with no **`Files`** drawer toggle) and the sticky file header must remain always visible while scrolling (never auto-hiding).

- **Ex 12.1 (Phone opens to full-width reading with drawer):** Opening `lens review` at `390x844` renders the document across the full width with zero horizontal page overflow; tapping **`Files`** opens the drawer with `aria-expanded="true"`; selecting a file loads it and closes the drawer (`aria-expanded="false"`).
- **Ex 12.2 (Drawer dismissal):** Opening the drawer and pressing `Escape` or tapping the backdrop closes it without changing the displayed file.
- **Ex 12.3 (Auto-hiding header & safe restore):** Scrolling down `200px` on a `390x844` viewport hides the sticky file header; scrolling up or opening an inline comment editor or receiving an update banner restores the header immediately without jumping the scroll position.
- **Ex 12.4 (Desktop pinned header & persistent sidebar):** Opening at `1440x900` displays the persistent left sidebar (no **`Files`** drawer toggle) and keeps the sticky file header pinned and visible when scrolling `500px` down a long document.
- **Ex 12.5 (Tall-section bottom footer & shared comment editor):** At both `1440x900` and `390x844`, scrolling to the end of a tall Markdown section displays **`Add Comment`** and **`Mark Reviewed`** in the section footer directly above existing comments; clicking either the top or bottom **`Add Comment`** button opens and focuses the same single draft editor at the bottom of that section (never creating duplicate editors), and clicking **`Mark Reviewed`** in the footer updates the top bar badge to `Reviewed` and flips the footer control to **`Mark Unreviewed`** (`aria-pressed="true"`).

### R13: Inline Mobile Diagrams, Horizontal Math Scroll & Fullscreen SVG Zoom Lightbox

PlantUML, Mermaid, and mathematical formulas must remain rendered inline on narrow viewports (never omitted or hidden). Wide display-math equations must scroll horizontally inside their own container without forcing horizontal page overflow.

- **Lightbox activation & controls:** Activating (tap, click, or `Enter`/`Space` when focused) any successfully rendered PlantUML or Mermaid SVG must open a fullscreen diagram lightbox (`role="dialog"`, `aria-modal="true"`, accessible label naming the diagram) displaying the SVG centered at fit-to-screen scale with:
  - pinch-to-zoom (two-finger touch gesture) and pointer/touch drag panning when zoomed above fit scale,
  - explicit **`+`** (zoom in), **`-`** (zoom out), **`Reset`** (return to fit scale and center), and **`Close`** buttons,
  - dismissal via `Escape` or backdrop tap/click, restoring keyboard focus to the triggering inline diagram, and
  - clean portrait ↔ landscape re-layout without clipping or losing the active diagram.
- **Security & CSP invariance:** The lightbox must operate strictly inside Lens's existing Content Security Policy (`CSP`) with zero external content delivery networks (`CDN`), zero inline `<script>` tags, and zero unescaped HTML injection.
- **Failed renders excluded:** A PlantUML or Mermaid block that failed to render must keep its inline error message and collapsible source disclosure (`ADR-011`) and must **not** attach a lightbox trigger or open an empty dialog.

- **Ex 13.1 (Inline rendering & wide math scroll):** At `390x844`, a spec with PlantUML, Mermaid, and a wide display-math equation displays all three inline; the wide equation scrolls horizontally inside its own container while document-level horizontal overflow remains zero.
- **Ex 13.2 (Zoom, pan, reset, and keyboard close):** Tapping a rendered Mermaid SVG opens the fullscreen lightbox (`role="dialog"`, `aria-modal="true"`); tapping **`+`** enlarges the diagram and dragging pans it; **`Reset`** restores fit-to-screen scale; pressing `Escape` closes the lightbox and returns focus to the triggering diagram.
- **Ex 13.3 (Landscape rotation):** Rotating from `390x844` to `844x390` while the lightbox is open keeps the diagram visible and fitted cleanly with accessible controls.
- **Ex 13.4 (Failed diagram does not open lightbox):** Clicking a failed PlantUML error block shows/toggles its error source disclosure only and opens no lightbox dialog.

## 3. External Operation Contracts

This specification introduces no new HTTP, CLI, or persistence operations; all behaviors operate strictly on existing rendered views (`R3`, `R4`) inside the browser.
