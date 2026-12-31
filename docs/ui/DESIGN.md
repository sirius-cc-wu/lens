---
type: "Design System"
title: "Lens Visual Design System"
description: "Defines Lens's warm editorial paper color tokens, typography scale, spacing, semantic badges, responsive layout rules, and mobile PWA component grammar across viewer, review workbench, and deck surfaces."
id: "UI-DESIGN-SYSTEM"
status: "accepted"
tags: [ui, design-system, tokens, accessibility, pwa, lens]
generated: { by: "agent/thinker", at: "2026-12-30T08:45:00+08:00" }
verified: { by: "human:sirius", at: "2027-01-01T02:54:00+08:00" }
---

# Lens Visual Design System

Provenance: [`REQ-WORKTREE-DECK`](../requirements/worktree-deck.md) · [`REQ-REVIEW-WORKBENCH`](../requirements/review-workbench.md) · [`app.css`](../../src/viewer/assets/app.css) · [`document-content.css`](../../src/viewer/assets/document-content.css) · [`review.css`](../../src/viewer/assets/review.css)

## 1. Visual Identity & Principles

Lens looks like a **warm editorial paper reading desk**, not a SaaS dashboard:

- **Print-calm surfaces:** Warm rag-paper canvas (`#f4f1ea`) with crisp cream paper sheets (`#fffdf8`), deep forest-ink typography (`#1d2826`), and terracotta editorial accents (`#8b3f21`).
- **Structure through rules, not drop shadows:** Use `2px–3px` heavy ink rules for headers, `1px` warm stone borders for containers, and `4px` semantic left rails for state. Reserve shadows strictly for floating chrome (banners, drawers, modals, lightbox).
- **Content-first recession:** Once a section is marked `Reviewed`, its body recedes (`opacity: .65`, restoring to `1` on hover/focus) so unreviewed and updated prose commands immediate attention.
- **Zero external dependencies:** Use system serif, sans, and monospace stacks for UI and prose (bundled KaTeX `data:font/woff2` assets stay local for math). Zero external webfonts, zero external CDNs, zero notification prompts, and zero decorative animations.

## 2. Color Tokens

### Paper & Surfaces

| Role | Token / Usage | Hex |
| :--- | :--- | :--- |
| Reading desk canvas | `body`, sticky top header, export preview | `#f4f1ea` |
| Paper sheet / card | Articles, tables, comment cards, inputs, secondary buttons | `#fffdf8` |
| Secondary chrome | Sidebar drawer, `.puml-toggle` track | `#ebe6dc` |
| Subtle tinted surface | Resolved panel, line comments row, empty sidebar | `#f6f3ec` |
| Metadata key cell | `.document-metadata th` | `#f8f5ee` |
| Alternating / snippet fill | Even table rows, comment snippet | `#f0ebe2` |
| Code block fill | `pre` | `#e5e0d7` |
| Badge / hover / SHA pill | Count badges, hover links, `.review-head` | `#dfd9cd` |

### Ink

| Role | Usage | Hex |
| :--- | :--- | :--- |
| Primary ink | Body text, titles, primary buttons, heavy rules | `#1d2826` |
| Strong secondary | Secondary controls, counts, resolved toggle | `#3a3731`, `#47443c`, `#4a4740` |
| Muted body | Notices, comment anchors, document header subtitle | `#555147` |
| Meta / group labels | Eyebrow metadata, file meta, section labels | `#5c5a54` |
| Subtle / line numbers | Diff line numbers, source gutter | `#6c685f`, `#7a756b` |

### Borders & Rules

| Role | Usage | Hex |
| :--- | :--- | :--- |
| Heavy rule | Document/file header bottom (`3px`), sidebar header (`2px`) | `#1d2826` |
| Container border | Cards, sidebar, banners, tables, metadata | `#b6b0a4` |
| Control border | Standard buttons, selects, default comment rail | `#8f897d` |
| Diff / comment border | Diff containers, comment cards, resolved panel | `#c9c2b6` |
| Table divider | Table cell rules, line-comment row borders | `#d4cec3` |
| Soft hairline | Metadata rows, line-number divider, diff number gutter | `#e0dbd1`, `#e6e1d6` |

### Editorial Accent

| Role | Usage | Hex |
| :--- | :--- | :--- |
| Terracotta primary | `.eyebrow`, active file border, links, focus ring | `#8b3f21` |
| Terracotta dark | Link hover, targeted source line number | `#5a2712` |
| Unreviewed badge | Text `#7c3513` on `#f3e0cd` | `#7c3513` / `#f3e0cd` |
| Frontmatter error panel | Background with `4px` `#8b3f21` left rail | `#fff4ed` |

### Semantic Status Palette

| Family | Primary / Rail | Text on Fill | Background / Subtle Fill | Use |
| :--- | :--- | :--- | :--- | :--- |
| **Success / Added / Reviewed** | `#2c7a4b` (`#23633c` pressed) | `#1a5430` / `#143d22` | `#dceee2` / `#e6f4ea` (num `#d2ebd9`) | Added files, published comments, reviewed sections (`#467357` on `#b6cabd` border), diff `+` lines |
| **Warning / Updated** | `#b87c14` (`#c29b38` border) | `#4c3500` / `#6e4500` | `#fdf4dc` / `#f8e8c8` | Update banner, `Updated` sections, modified file badge, base-diff unavailable |
| **Target Highlight** | — | `#5a2712` | `#fff2c6` (num `#f8e19b`) | Deep-linked `#L` source line highlight |
| **Danger / Blocker / Removed** | `#8c2614` (`#9c2f19` error, `#b54d38` alert border) | `#8c2614` / `#6e1f10` / `#7a2110` | `#f5d8d2` / `#fde9e4` / `#fbe9e7` / `#fff0ed` / `#fff7f4` | Blockers, deleted/orphaned items, branch-mismatch banner, error banners, diff `-` lines, removed sections |
| **Info / Changed / Question** | `#2b6cb0` | `#1e4273` | `#dde6f5` / `#dbeafe` / `#e8eef7` / `#e8f1fa` | `Modified vs base` rail/badge, `Question` severity, renamed files, hunk headers, active view toggles |
| **Added-vs-Base Teal** | `#1d7a8a` | `#0f525d` | `#d4eff2` | `Added vs base` section rail and badge |

### Scrims & Dark Overlays

| Role | Value |
| :--- | :--- |
| Drawer backdrop | `rgba(29, 40, 38, .42)` |
| Export modal backdrop | `rgba(29, 40, 38, .45)` |
| Lightbox backdrop / toolbar | `rgba(20, 28, 26, .92)` / `rgba(29, 40, 38, .96)` |
| Lightbox high-contrast focus ring | `#f4c27a` (`3px` outline) |

## 3. Typography & Editorial Hierarchy

| Stack | CSS Font Family | Used For |
| :--- | :--- | :--- |
| **Reading Serif** | `Georgia, serif` | Body prose, Markdown documents, editorial card titles where long-form reading dominates |
| **UI Sans** | `system-ui, sans-serif` | Navigation, eyebrows, buttons, badges, card metadata, banners, forms, pairing & offline notices |
| **Technical Mono** | `ui-monospace, SFMono-Regular, Consolas, Menlo, monospace` | Worktree paths, branch names, short SHAs, diffs, source code, CLI commands (`lens card export ...`) |

Key scale and treatment:

- **Eyebrow (`.eyebrow`):** `0.75rem` (`12px`), `800` weight, `uppercase`, `letter-spacing: 0.14em`, `#8b3f21`.
- **Group Header (`.review-group-title`):** `0.72rem`, `800` weight, `uppercase`, `letter-spacing: 0.09em`, `#5c5a54`.
- **Article / Document `h1`:** `clamp(1.8rem, 4vw, 2.8rem)` (review) / `clamp(2rem, 5vw, 3.5rem)` (viewer), line-height `1.05–1.1`, `overflow-wrap: anywhere`.
- **File / View Heading:** `0.95rem–1.05rem`, `700` weight, UI Sans.
- **Body Prose:** `line-height: 1.55`.
- **Compact Status Badges:** `0.68rem`, `700` weight, `uppercase`, `letter-spacing: 0.03em`.
- **Numeric Counters / Zoom / Timestamps:** Use `font-variant-numeric: tabular-nums` where values align or update live.

## 4. Geometry, Elevation, Spacing & Motion

- **Border radii:** Sharp and restrained — `0` (document surfaces, tables, notice blocks), `3px` (buttons, badges, inline pills), `4px` (cards, banners, diff containers, sidebar links), `6px` (modals). Avoid capsule/pill-everywhere shapes.
- **Semantic left rails:** `4px` solid left border for section state, comment cards, frontmatter errors, and removed-section disclosures. When a section carries both a base-diff state (`modified`/`added`) and a review state (`reviewed`/`updated`), layer a `box-shadow: inset 3px 0 0 <base-color>`.
- **Elevation:** Flat paper surfaces; shadows only on floating chrome (`0 2px 6px rgba(29, 40, 38, .08)` banners, `0 8px 28px rgba(29, 40, 38, .2)` drawer, `0 12px 32px rgba(29, 40, 38, .25)` modal).
- **Spacing rhythm:** `1rem` baseline card/main padding on mobile (`1.5rem 2rem` on desktop); `0.4rem–0.75rem` control gaps; `1.25rem` vertical rhythm between sections/groups.
- **Motion:** Functional transitions only (`150ms ease` reviewed opacity, `180ms ease` drawer slide and sticky header auto-hide). Respect `prefers-reduced-motion: reduce` by disabling slide/fade durations on new PWA surfaces.

## 5. Responsive & Mobile Touch Rules

- **Mobile breakpoint:** `<= 768px` collapses to a single vertical column (`minmax(0, 1fr)`).
- **Zero horizontal overflow:** `document.documentElement.scrollWidth <= window.innerWidth` at `390×844` across inbox, card review, pairing, and offline views. Wide tables/code/diagrams scroll internally inside bounded containers (`overflow-x: auto; max-width: 100%`).
- **Touch targets:** On mobile Deck PWA surfaces, all interactive actions (`Open`, `Complete Review`, `Defer`, `Dismiss`, `Copy Handoff`, `Copy Export`, `← Waiting for You`, `Retry Connection`, and pairing submit) must maintain at least `44px` minimum height and comfortable spacing between destructive/retiring actions and primary read/open actions.
- **Sticky header & drawer safety:** Reuse the `180ms` transform-based auto-hiding sticky header with mandatory `:focus-within` reveal so keyboard/screen-reader focus never lands off-screen.
- **Focus visibility:** Explicit `outline: 3px solid #8b3f21; outline-offset: 2px` on light paper (`#f4c27a` on dark scrims) for keyboard focus.

## 6. Worktree Deck Mobile PWA Component Grammar

Grounded in [`REQ-WORKTREE-DECK`](../requirements/worktree-deck.md) (`R-DK-1`–`R-DK-6`) using the selected **Editorial Card Stack + Pinned Bottom Thumb Bar** layout.

### 6.1 `Waiting for You (N)` Inbox (`R-DK-4`, `R-DK-6`)

- Editorial header (`eyebrow`: `LENS DECK`, heading: `Waiting for You (N)`, subtle connection status label without push-notification bells or red dot badges).
- Queue ordered oldest-first (`queue_at` asc, `id` asc).
- Calm reconnect banner (`review-banner-update` tint) on transient SSE disconnects without full-page reload or blocking existing cards.
- Empty state: bounded cream sheet (`1px dashed #b6b0a4` on `#f6f3ec`) reading exactly `No cards waiting for you`.

### 6.2 Review Card Surface — Editorial Card Stack (`R-DK-4`, `R-DK-5`)

- Full archival paper cards stacked in a single vertical column (`gap: 0.75rem`; `#fffdf8`, `1px solid #b6b0a4`, `4px` radius, `4px` terracotta `#8b3f21` left rail).
- Metadata: escaped plain-text `title`, optional `project / initiative`, `REVIEW` kind badge, monospace `worktree / branch`, timestamp (exact `R-DK-3` timestamp field pinned in Stage 3 `ARCH-WORKTREE-DECK`), and optional `summary`.
- Dedicated 3-button bottom action strip (`>= 44px` tall, `border-top: 1px solid #e0dbd1`): **`Open`** (primary `#1d2826`), **`Defer`** (secondary `#fffdf8`), and **`Dismiss`** (danger-bordered `#b54d38` / `#8c2614`).
- Worktree availability and branch-mismatch checks are evaluated when opening `/cards/<id>/...` (`R-DK-5`), keeping the inbox strictly grounded in `R-DK-3`'s persisted card schema without speculative background repo polling.

### 6.3 Per-Card Review Workbench Wrapper — Pinned Bottom Thumb Bar (`/cards/<id>/...`, `R-DK-5`)

- Left-aligned `← Waiting for You` back link (`>= 44px` tall) returning to `/` so standalone PWA windows always provide a non-mutating exit path.
- Reuses the full `REQ-REVIEW-WORKBENCH` single-column reader (section states, Rendered/Diff toggle, inline comments, lightbox), with **`R9.2`'s standalone `Switch Review Context` reload button suppressed** (card review views stay pinned to their push-time branch and must never load wrong-branch files).
- Card resolution actions live in a **pinned bottom thumb bar** (`position: sticky; bottom: 0`, `z-index: 25` — strictly below drawer backdrop `40`, sidebar `50`, export modal `100`, and lightbox `120`; `#f4f1ea` surface, `border-top: 2px solid #1d2826`, honoring `env(safe-area-inset-bottom)`) with matching bottom padding and scroll clearance on the scrolling body so comments, `#L` anchors, and forms are never obscured.
- Controls (`>= 44px` tall): **`Complete Review`** (primary `#23633c`), **`Defer`** (secondary `#fffdf8`), and **`Dismiss`** (danger-bordered `#b54d38` / `#8c2614`).
- Inline failure notices (using `#fde9e4` fill, `#b54d38` border, `#6e1f10` text — **without** `Switch Review Context`):
  - **Deleted / unreadable worktree:** States the push-time worktree is unavailable and never loads fallback files.
  - **Branch mismatch:** Names both the pinned push-time branch and the currently checked-out branch, refusing to load wrong-branch files.
  - In both cases, **`Defer`** and **`Dismiss`** remain enabled and **`Complete Review`** is disabled.

### 6.4 Terminal Card Summaries (`R-DK-5`)

- Left-aligned `← Waiting for You` back link above the terminal summary header.
- **`completed` (in-place on completion and on reopen):** Read-only summary sheet with `#2c7a4b` left rail, zero mutation controls (`Complete Review`, `Defer`, `Dismiss` removed), published comment count, and two stacked full-width `>= 44px` controls:
  - **`Copy Handoff`** (primary `#1d2826`) — copies a ready-to-paste prompt referencing `lens card export <card-id> --json`.
  - **`Copy Export`** (secondary `#fffdf8`) — copies the frozen `published` Markdown export (`resolved` excluded, zero `draft`).
  - If clipboard access is denied or unavailable, immediately reveal a visible, selectable monospace `<textarea>` (`white-space: pre; overflow-x: auto`) so CLI commands remain unbroken and easy to copy.
- **`dismissed`:** Read-only summary sheet with muted `#8f897d` left rail, stating drafts remain unpublished, with **zero** mutation or copy-export controls.

### 6.5 Pairing (`/pair`) & Offline (`/offline.html`) Surfaces (`R-DK-2`, `R-DK-4`)

- **Pairing:** Centered single-column paper card (`<= 440px` on desktop) on `#f4f1ea`, `LENS DECK` eyebrow, explicit reassurance that opening the link does not consume the code, monospace code input, primary `Pair Device` button (`>= 44px`), and inline danger notice for expired, invalid, or rate-limited codes (never revealing code validity).
- **Offline:** Calm paper sheet on `#f4f1ea` stating the deck host is unreachable, clarifying private card/review data is not cached offline, and offering a single manual `Retry Connection` button (zero auto-reload loops).

## 7. Strict Anti-Patterns ("Never Do")

- **Never** load external CDNs, external webfonts, icon libraries, or third-party scripts (bundled local KaTeX `data:font/woff2` math assets are permitted).
- **Never** request notification permissions, render red unread-count dot badges, or register Web Push.
- **Never** render side-by-side diffs on desktop or mobile.
- **Never** insert agent-supplied strings (`title`, `summary`, `project`, `initiative`, comments, branch names) via raw HTML (`innerHTML`). Always escape or use `textContent`.
- **Never** persist card payloads, comments, or worktree content inside `CacheStorage` or offline browser storage.
