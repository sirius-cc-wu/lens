---
type: "Feature Specification"
title: "Review Workbench Base Comparison and Single-Column Diffs"
description: "Prescriptive black-box requirements for Markdown Changed-vs-base section highlighting, per-section single-column diffs, and single-column unified diffs for unpushed code in lens review."
id: "REQ-REVIEW-CHANGE-DIFF"
status: "accepted"
verified: { by: "human:sirius", at: "2026-12-28" }
tags: [requirements, specification, review-workbench, diff, markdown, code-review]
generated: { by: "agent/thinker", at: "2026-12-27T22:05:00+08:00" }
---

# Review Workbench Base Comparison and Single-Column Diffs

Provenance: [`PROP-AGENT-PUSHED-CARD-INBOX`](../../proposals/agent-pushed-card-inbox-and-mobile-pwa.md) · [`REQ-REVIEW-WORKBENCH`](../review-workbench.md)

## 1. Scope & Terms

This companion specification defines how `lens review` highlights changes relative to the resolved comparison branch (`base`, using the common ancestor commit `merge-base(base, HEAD)` defined in `R2`) across both Markdown specifications and non-Markdown code files—using strictly **single-column** diff presentations (never side-by-side diffs at any viewport width).

- **Base-change status:** Per-section comparison of the displayed snapshot against `merge-base(base, HEAD)`: `unchanged`, `added`, or `modified`. This axis is independent of (`orthogonal` to) the reviewer's per-section reading state (`Unreviewed`, `Reviewed`, `Updated` from `R5`).
- **Unified diff hunk:** A contiguous block of added (`+`), removed (`-`), and surrounding unchanged context lines (`3` context lines) rendered in a single vertical column.

## 2. Prescriptive Rules & Example Mapping

### R10: Markdown `Changed vs base` Section Highlighting & Per-Section Single-Column Diff

For every authorized Markdown file in the displayed snapshot, Lens must compute a base-change status (`unchanged`, `added`, or `modified`) for each partitioned section (`R5`) by comparing its normalized section hash against the corresponding section key in the file at `merge-base(base, HEAD)` (using the old path for `renamed` files). On newly `added` files (absent at `merge-base`), every section must be marked `added`. Any section present at `merge-base` that is absent from the displayed snapshot must appear inside a single collapsed, read-only **`Removed sections from base (N)`** disclosure without creating or mutating `R5` section states or `R6` comment keys.

- **Visual distinction:**
  - `added` and `modified` sections must render a visible **`Added vs base`** or **`Changed vs base`** badge and a section-container accent (such as a colored left border that stays visible while scrolling tall sections, without altering body text contrast) immediately on first open—before the reviewer marks anything `Reviewed`.
  - `unchanged` sections must remain at normal full-contrast readability (not visually muted by base-change status, avoiding visual collision with `R5` `Reviewed` sections).
  - A section that is `Updated` under `R5` (previously marked `Reviewed`, then changed in a newer snapshot) must display a distinct `Updated` accent distinguishable from `Changed vs base`, `Unreviewed`, and `Reviewed`.
- **Navigation and filtering controls:**
  - **`Next Changed`**: rendered in the sticky file header bar (`R12`), appears enabled only when at least one section is `added` or `modified`; jumps smoothly to and focuses the next `added` or `modified` section in document order (keeping its heading unobstructed below the sticky header), wrapping from the last changed section back to the first (omitted or disabled when `added + modified == 0`, including removed-only edits).
  - **`Changed Only`**: rendered in the sticky file header bar (`R12`), appears enabled whenever `added + modified + removed > 0`; toggles hiding `unchanged` sections without mutating `R5` reviewed states or `R6` comments (and keeping the **`Removed sections from base (N)`** disclosure visible when present).
  - When zero sections differ from `base` (such as an unchanged linked reference file, zero-textual-change `renamed`/mode-only `modified` file, or whitespace-only edit normalizing to the same hash), both controls must be omitted or disabled.
- **Per-section single-column diff toggle:** Every `modified` or `added` Markdown section must provide a **`Diff`** / **`Rendered`** toggle (default: `Rendered`) that displays a **single-column** unified diff of that section's raw Markdown text against the matching `base` section (or all `+` lines for `added` sections), never side-by-side. While in `Diff` mode, `Mark Reviewed` / `Mark Unreviewed` (`R5`) and section comments (`R6`) must remain usable.
- **Base-read fallback & validation:** `deleted` changed files must return `R3`'s deleted-file notice with no diff controls. If the working-tree Markdown file is valid UTF-8 text (`<= 2,097,152` bytes) but the `base` entry is binary, invalid UTF-8, exceeds `2,097,152` bytes, or is a non-regular Git object (such as a symlink or submodule replaced by a regular file), Lens must render the working-tree Markdown document normally with a non-blocking `Base diff unavailable` notice and mark base-change status unavailable (omitting `Changed Only`, `Next Changed`, and per-section `Diff` toggles). Missing/invalid tokens must return `HTTP 401` (`R1`), unauthorized paths must return uniform `HTTP 404` (`R3`, taking precedence over `snapshot_id` checks), and unknown, evicted, or cross-branch `snapshot_id` values must return `HTTP 409` (`R5`).

- **Ex 10.1 (First open on a modified living spec):** Opening a 25 KB spec where only `R5` and `OC-RW-3` changed relative to `main` highlights `R5` and `OC-RW-3` with `Changed vs base` badges and section-container accents on first open while keeping untouched sections at normal full contrast; clicking **`Next Changed`** from the sticky file header jumps repeatedly between them without scrolling the control out of view; toggling **`Changed Only`** shows only `R5` and `OC-RW-3`.
- **Ex 10.2 (Renamed spec compares against `old_path`):** `docs/old.md` renamed to `docs/new.md` with one edited heading marks only that heading `modified` and untouched headings `unchanged`.
- **Ex 10.3 (Newly added spec & removed base section):** Every section of an added file displays `Added vs base`; deleting `§3` from an existing file (with no added/modified sections) surfaces `§3` inside the collapsed read-only **`Removed sections from base (1)`** disclosure with zero `Mark Reviewed` button, zero impact on reviewed/unreviewed section counts, **`Changed Only`** enabled, and **`Next Changed`** omitted/disabled.
- **Ex 10.4 (Distinct `Updated` accent):** Marking `§1` `Reviewed` and then committing a mid-review edit to `§1` keeps `§1` visually distinct as `Updated` after `Apply & Stay Here`, distinguishable from a never-reviewed `Changed vs base` `§2`.
- **Ex 10.5 (Unreadable/binary/oversized/non-regular base fallback):** When a valid UTF-8 spec was converted from an oversized (`> 2 MB`), binary, symlink, or submodule `base` entry, Lens renders the current spec with a non-blocking `Base diff unavailable` notice and omits `Changed Only` / `Next Changed` / per-section `Diff` toggles.
- **Ex 10.6 (Section `Diff` mode keeps `R5`/`R6` active):** Toggling a `modified` section from `Rendered` to `Diff` displays a single-column unified diff of its raw Markdown text while keeping `Mark Reviewed` / `Mark Unreviewed` (`R5`) and section comment creation (`R6`) usable.

### R11: Single-Column Unified Diff for Unpushed Non-Markdown Text (`Code & Tests` & `Specs & Docs`)

For every authorized non-Markdown UTF-8 text file—whether grouped under **Code & Tests** or **Specs & Docs** (including `.json`, `.yaml`, `.txt`, and standalone `.puml` files when viewed in `Source` mode per `R3`)—Lens must offer a **single-column** **`Diff`** / **`Full File`** view toggle (never side-by-side at any viewport width) comparing `merge-base(base, HEAD)` (using `old_path` for `renamed` files) through the displayed snapshot's working tree.

- **Default mode & hunk format:**
  - `modified` and `renamed` files with textual changes must open in **`Diff`** mode by default, showing unified hunks with `3` context lines: removed lines (`-`) with old line numbers only, added lines (`+`) with new line numbers only, and unchanged context lines with old and new line numbers—all in one vertical column.
  - Newly `added` files must display all lines as `+` added lines in `Diff` mode and full line-numbered content in `Full File` mode (either default is permitted; toggle must remain available).
  - **`Full File`** mode must display the complete line-numbered working-tree file (`L1..Ln`) with subtle gutter indicators marking lines added or modified relative to `base`.
  - Deep-linking to a source line anchor (`#L42` or `#L42-L60`) must automatically reveal and highlight the target line(s), switching to **`Full File`** mode if the target line lies outside visible `Diff` hunks.
  - Unchanged linked source files (not in the changed-file list) and zero-textual-change `renamed` (`git mv`) or mode-only `modified` (`chmod +x`) files must open in **`Full File`** mode without displaying a `Diff` toggle.
- **Comment anchor compatibility (`R6`/`R7`):** Line-anchored comment creation must bind strictly to existing working-tree lines (`1..=line_count`—i.e., added and context lines in `Diff` mode, and any line in `Full File` mode). Deleted diff lines (`-`) must render strictly as read-only context with no comment-creation trigger, keeping `R6`/`R7` `lines` anchor and export schemas unchanged.
- **Fail-closed & fallback boundaries:** `deleted` changed files must return `R3`'s deleted-file notice with no diff controls. Working-tree files `> 2,097,152` bytes or binary (NUL / invalid UTF-8) must return `R3`'s oversized or binary notice (preceding diff computation). When the working-tree file is valid UTF-8 text (`<= 2 MB`) but the `base` entry is binary, invalid UTF-8, `> 2 MB`, or a non-regular Git object (such as a symlink or submodule replaced by a regular file), Lens must fall back to **`Full File`** mode with a non-blocking `Base diff unavailable` notice rather than failing the request. Missing/invalid tokens must return `HTTP 401` (`R1`), unauthorized paths must return uniform `HTTP 404` (`R3`, taking precedence over `snapshot_id` checks), and unknown, evicted, or cross-branch `snapshot_id` values must return `HTTP 409` (`R5`).

- **Ex 11.1 (Default single-column diff on modified code):** Clicking modified `src/service.rs` opens single-column unified `Diff` hunks with `3` context lines; toggling **`Full File`** shows all lines `L1..Ln` with changed-line gutter indicators.
- **Ex 11.2 (Read-only deleted lines & valid working-tree anchors):** In `Diff` mode, clicking a `+` added line or context line opens the `R6` line-comment editor anchored to its working-tree line number; `-` removed lines expose no comment button.
- **Ex 11.3 (Deep-link outside diff hunk):** Navigating to `src/service.rs#L120` when only lines `10–18` changed switches automatically to **`Full File`** mode and scrolls to/highlights `#L120`.
- **Ex 11.4 (Oversized/binary working tree vs. oversized/binary/non-regular base):** A 10 MB working-tree file returns `R3`'s oversized notice without reading past 2 MB; a valid 4 KB UTF-8 working-tree file whose `base` entry was binary, 10 MB, a symlink, or a submodule opens in **`Full File`** mode with `Base diff unavailable`.
- **Ex 11.5 (Unauthorized path & `snapshot_id` precedence):** Requesting diff data for `../outside.rs` or `.git/config` (even with an evicted `snapshot_id`) returns uniform `HTTP 404`.
- **Ex 11.6 (fail — evicted/cross-branch `snapshot_id`):** Requesting base comparison for an authorized changed file with an unknown, evicted, or cross-branch `snapshot_id` returns `HTTP 409`.

## 3. System Sequence Diagram

```mermaid
sequenceDiagram
    actor Reviewer
    participant Browser
    participant Lens

    Reviewer->>Browser: Open modified spec or code file
    Browser->>Lens: Request file view for displayed snapshot ID
    Lens-->>Browser: Return rendered content, base-change statuses, and single-column diff data
    Browser-->>Reviewer: Highlight Changed-vs-base sections (or open Diff hunks for code)
    Reviewer->>Browser: Toggle Diff / Rendered (or Diff / Full File) or filter Changed Only
    Browser-->>Reviewer: Switch view in place preserving Mark Reviewed and line-comment triggers
```

## 4. External Operation Contracts

| ID | Operation | Preconditions | Postconditions | Failures |
|---|---|---|---|---|
| `OC-RW-6` | `get_base_comparison(token, path, snapshot_id)` | Valid token (`R1`); authorized path (`R3`); valid `snapshot_id` (`R5`). | Returns section base-change statuses (`unchanged`, `added`, `modified`) and removed base sections for Markdown (`R10`), single-column unified diff hunks / changed-line markers for eligible non-Markdown text files (`R11`), `R3`'s deleted-file notice with no diff controls for `deleted` files, or `Base diff unavailable` fallback if `base` entry is binary/invalid UTF-8/oversized/non-regular. | `HTTP 401` (`R1`), uniform `HTTP 404` (`R3`, preceding `snapshot_id` checks), `HTTP 409` on unknown/evicted/cross-branch `snapshot_id` (`R5`). |
