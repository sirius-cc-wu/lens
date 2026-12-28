---
type: "Improvement Proposal"
title: "Diff Since Reviewed for Updated Markdown Sections"
description: "Proposes storing bounded last-reviewed Markdown section text in Lens's external review store so Updated sections can display a single-column Since Reviewed delta even on newly added files."
id: "PROP-DIFF-SINCE-REVIEWED"
status: "draft"
tags: [proposal, review-workbench, diff, sections, updated, ux]
generated: { by: "agent/thinker", at: "2026-12-28T22:18:00+08:00" }
---

# Diff Since Reviewed for Updated Markdown Sections

## 1. Problem

When a reviewer marks a Markdown section **`Reviewed`** (`R5`) and a coding agent later makes a small edit—such as adding one row to a table—Lens flips that section from **`Reviewed`** to **`Updated`** after **`Apply & Stay Here`**. However, the existing per-section **`Diff`** toggle (`R10`) always compares against `merge-base(base, HEAD)`:

- On a **newly added file**, every line renders as `+` added against `base`, burying a one-line mid-review edit.
- On a **long modified section**, mid-review edits blend into earlier branch changes already reviewed in previous passes.

Because `R5` currently persists only each reviewed section's normalized hash, Lens knows *that* the section changed since it was reviewed, but cannot show *what* changed since the last review pass.

## 2. Proposed Direction

Store a bounded copy of the last-reviewed raw Markdown text alongside the normalized section hash in Lens's owner-private external review store (`R5`/`R8`) when the reviewer clicks **`Mark Reviewed`** or **`Mark File Reviewed`**. When a section later flips to **`Updated`**, surface a single-column **`Since Reviewed`** diff view showing only the exact lines changed from the last-reviewed text to the displayed snapshot, reusing the existing pure-Rust Myers/LCS unified-hunk builder in `src/review/diff.rs`.

Unmarking a section (`Mark Unreviewed` / `Mark File Unreviewed`) or re-marking it **`Reviewed`** discards or refreshes the stored baseline text so stale snapshots do not accumulate.

## 3. Options & Trade-Offs

| Option | Approach | Trade-Offs |
|---|---|---|
| **Option A (Recommended)** | Store bounded normalized UTF-8 section text alongside the section hash in the external review JSON store (or a sibling owner-private blob), falling back gracefully to hash-only tracking when a section exceeds the byte cap or predates this feature. | Works reliably for **uncommitted working-tree edits**, amended commits, and rebased branches; modest external disk usage bounded by cap; zero writes inside target repos. |
| **Option B** | Record only the reviewed `snapshot_sha` and reconstruct baseline text via `git show`. | Zero extra text stored, but **breaks** for uncommitted edits (common during active agent loops), amended commits, and garbage-collected objects. |

## 4. Open Questions (For Future Requirements Discovery)

1. **Byte cap & fallback:** What per-section and per-file UTF-8 byte cap keeps the review store snappy while covering realistic spec sections (e.g., `64 KiB` per section / `1 MiB` per file), and should oversized sections silently degrade to hash-only `Updated` tracking with a short inline note?
2. **UI toggle grammar:** On an **`Updated`** section in a **modified** file, should the section top bar offer a compact three-way toggle (`Rendered` / `Since Reviewed` / `vs Base`), or default **`Diff`** to `Since Reviewed` when available?
3. **Backward compatibility:** Existing persisted `Reviewed` entries lack stored text; should they continue showing **`Updated`** normally (hash-only) until re-marked `Reviewed`, without forcing any migration error?
4. **Orphaned / removed sections:** If an agent deletes a previously reviewed section, should Lens keep only the `R10` base-removed disclosure or also surface a transient notice that a reviewed section disappeared?

## 5. Non-Goals & Scope

- Explicitly **deferred outside** `REQ-WORKTREE-DECK` (this proposal changes zero rules, contracts, or scope in `docs/requirements/worktree-deck.md`).
- No commit-by-commit Git history browser, side-by-side diff view, or writes inside any target Git repository or `.git/`.
