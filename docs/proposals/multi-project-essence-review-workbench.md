---
type: "Improvement Proposal"
title: "Multi-Project Essence Progress Deck and Pre-PR Review Workbench"
description: "Expands Lens with an optional multi-project progress monitor using Essence alpha state cards and an integrated pre-PR and GitHub pull-request review workbench for specifications, diagrams, and code."
id: "PROP-MULTI-PROJECT-ESSENCE-REVIEW"
status: "accepted"
verified: { by: "human:sirius", at: "2026-12-23" }
tags: [proposal, multi-project, essence, cards, pre-pr-review, pull-request, workbench]
---

# Multi-Project Essence Progress Deck and Pre-PR Review Workbench

Status: accepted

## Decision Sought

Expand Lens with an optional, explicitly separate multi-project monitoring and
review surface—tentatively exposed through `lens deck` (progress deck) and
`lens review` (single-worktree pre-PR and pull-request review). This new
surface reuses Lens's existing per-user background service and document
rendering core while leaving ordinary `lens <path>` single-document viewing
unchanged.

This is a personal side-project scope expansion. Lens remains decoupled from
any AI coding-agent runtime and does not become a code editor, terminal
manager, or agent orchestration dashboard.

## Problem and Motivation

Working across several repositories, parallel branches, and coding agents
creates two recurring gaps:

1. **GitHub review breaks down when coding agents commit mid-review.** While
   reviewing long-form specifications (`docs/requirements/`,
   `docs/architecture/`, and `docs/decisions/`) and discussing revisions with a
   coding agent, the agent frequently edits and commits new changes before the
   review is finished. On GitHub, this forces repeated close-and-reopen cycles
   on the Markdown file, resets the whole-file "Viewed" checkbox whenever a
   single line changes, loses scroll position, and buries the latest commit
   inside the full pull-request (PR) diff—where PlantUML and Mermaid diagrams
   cannot be cross-linked to source lines anyway. Card-first AI studios such as
   Infinitary also intentionally fold away long documents and hide diffs to
   keep decisions terse.
2. **No calm cross-project progress view.** Tracking which isolated Git
   checkouts (`git worktrees`) are actively changing, stalled, failing
   continuous integration (CI), or waiting on human review checkpoints
   (`human-in-the-loop`, or `HIL`) currently requires hopping across terminals,
   repositories, and GitHub tabs.

Lens already provides local-only network endpoints (`loopback`) rendering
Markdown, YAML frontmatter, PlantUML, Mermaid, LaTeX math, and in-browser
`/source/...#L{start}-L{end}` links with automatic refresh. Building a live
spec/PR review workbench and multi-project progress deck on top of that core
closes both gaps without rebuilding a full agent studio.

## Core Design Principles

- **Truth from Git, repository docs, and GitHub.** Do not introduce a custom
  workflow database as the source of truth. Derive work status directly from
  Git state, repository documents, and GitHub metadata; keep only the user's
  repository list and draft review comments in user-local state (for example
  `~/.local/state/lens/`), with zero files written into target repositories.
- **Essence alpha state cards over generic Kanban.** Model real progress using
  the Software Engineering Method and Theory Essence framework
  (`SEMAT / Essence`), where core engineering progress dimensions (`alphas`)
  advance through checkable, evidence-backed states across **Requirements**,
  **Software System**, and **Work** rather than vague "To Do / Doing / Done"
  columns.
- **Card-driven calm ("Needs My Call" deck).** Surface only work that is
  blocked on the human reader (pending spec review, ready pre-PR review, open
  PR review, or failing CI). Collapse the action deck when nothing waits on
  the user.
- **Agent-harness agnostic.** Observe repository state on disk and export
  structured review feedback so any agent or human workflow can consume it,
  without coupling Lens to a specific agent CLI or API.

## Proposed MVP Surface

The minimum viable product (MVP) consists of two browser screens backed by one
background monitor daemon. The single-worktree review workbench ships first
because it directly eliminates the mid-review close/reopen loop.

### Screen 1: Live Spec and Pre-PR / PR Review Workbench (`lens review`)

Opened directly from a worktree (`lens review`) or by clicking any card in the
control tower:

- **Docs-first file grouping:** Works identically on a local branch range
  (`base..HEAD` plus uncommitted working-tree edits) and on an open GitHub PR.
  Changed files are grouped into **Specs & Docs** first (`docs/requirements/`,
  `docs/architecture/`, `docs/decisions/`, and other docs), then **Code &
  Tests**.
- **3-way document and diff view toggle:** Reuses Lens's Markdown, YAML
  frontmatter, PlantUML, Mermaid, KaTeX, and `/source/...` renderer with three
  modes:
  - **Rendered (latest):** Read the latest prose and rendered diagrams cleanly.
  - **Diff vs. base:** Inspect all changes across `base..HEAD` plus uncommitted
    edits.
  - **Delta since last look:** Inspect only `checkpoint_sha..HEAD` plus
    uncommitted edits, isolating what changed since the reviewer started or
    last acknowledged an update.
- **Non-disruptive live updates and reading-context preservation:** When a
  local agent saves or commits mid-review—or a background `git fetch` pulls a
  remote PR push—Lens does not yank the page or lose reading position. It
  shows a compact sticky update bar (for example:
  `New commit a1b2c3d (+14 / -3 in 2 sections) — [View Delta] [Apply & Stay Here]`)
  and restores scroll position, heading anchor, and open disclosures on
  refresh.
- **Per-section reviewed tracking:** Stores content hashes per Markdown heading
  in Lens's local SQLite state (`~/.local/state/lens/`) instead of GitHub's
  whole-file checkbox. When an agent edits one section mid-review, untouched
  sections remain marked reviewed and only the modified section highlights as
  `Updated`.
- **Anchored inline comments with Draft → Published safeguard:** Lets the
  reviewer attach local comments tagged `Blocker`, `Question`, or `Nit` to
  either a diff line or a rendered Markdown section/heading. New comments start
  as private `draft` entries and are never exposed to coding agents until the
  reviewer explicitly clicks **Publish for Agent** (or exports them), avoiding
  premature agent commits mid-review.
- **Two explicit review exits:**
  - *Pre-PR (local loop):* **Publish for Agent** marks draft comments ready so
    **Export Review for Agent** (UI copy/file) and agent-callable
    `lens review export --json` / `--markdown` return only published comments
    (file path, line or heading anchor, quoted snippet, severity, and
    comment); **Mark Reviewed** advances the recorded checkpoint commit SHA
    (`checkpoint_sha`) locally.
  - *Open GitHub PR:* **Submit Review to GitHub** posts draft comments through
    the `gh` CLI (`COMMENT`, `REQUEST_CHANGES`, or `APPROVE`) and displays
    existing PR threads.

### Screen 2: Multi-Project Control Tower (`lens deck`)

- **Top band — "Needs My Call" action deck:** A compact cross-project stack of
  actionable cards sorted by urgency or age (for example: requirements ready
  for human review, pre-PR branch ready to inspect, or open PR with failing CI
  or unresolved threads). Collapses cleanly when empty.
- **Main band — Project and workstream Essence board:** Groups active Git
  worktrees and PR branches under each registered project. Each workstream
  renders three Essence alpha state cards (`Requirements`, `Software System`,
  `Work`), a live activity pulse (`active`, `waiting`, `stale`, or `blocked`),
  and a filter bar (`All Projects`, `Needs Me`, `Active Now`,
  `Blocked / Stale`).

```text
Filter: [All Projects] [Needs Me] [Active Now] [Blocked / Stale]

Needs My Call (2)
  [repo-a / feat-auth]  HIL Spec Review Ready (2 docs changed)     [Open]
  [repo-b / PR #184]    CI Failed · 2 unresolved review threads    [Open]

Project: repo-a (base: main) — worktree: feat-auth · Active 2m ago (dirty)
+-------------------------+-------------------------+-------------------------+
| Requirements            | Software System         | Work                    |
| State: Acceptable       | State: Demonstrable     | State: Under Control    |
| [x] Rules defined       | [x] Architecture doc    | [x] Clean base merge    |
| [x] 0 open questions    | [x] Gate 1 passed       | [~] +320 / -45 lines    |
| [ ] Human reviewed      | [ ] Qualification doc   | [ ] No PR opened yet    |
+-------------------------+-------------------------+-------------------------+
```

## Two-Tier Progress Detection

To support both structured spec-driven repositories and ordinary repositories
with zero per-repo configuration, the monitor derives card states in two tiers:

| Tier | Applies To | Signals Read Automatically |
|---|---|---|
| **Tier 1: Universal Git + GitHub** | Every repository (including brownfield repos) | `git worktree list`, commits ahead/behind the base branch (e.g., `main` or `sirius`), dirty state, recent file-modification pulse (`active` / `waiting` / `stale`), doc-vs-code diff stats, and `gh` PR status, CI checks, and review threads |
| **Tier 2: Structured Docs Enrichment** | Repos using repository document metadata format (`Open Knowledge Format`, or `OKF v0.2`) and layered `docs/` | YAML frontmatter (`status`, `verified`) plus `docs/proposals/`, `docs/requirements/`, `docs/architecture/`, `docs/decisions/`, `docs/execution/`, and `docs/verification/qualification-*.md` to populate Essence alpha checklists and gate states |

A future low-coupling enhancement (not required for MVP) could read optional
phase labels appended to `~/.local/state/lens/events.jsonl` by external scripts
or hooks without adding runtime dependencies on any agent.

## Architecture and Packaging Direction

The backend stays in Rust inside or alongside Lens's existing `axum` service,
pushing updates to the browser through live browser update streams
(`Server-Sent Events`, or `SSE`).

```mermaid
flowchart LR
    Git["Git worktrees & diffs"] --> Monitor["Rust Monitor & API (axum + SSE)"]
    Docs["Repo docs & OKF frontmatter"] --> Monitor
    GH["GitHub CLI (gh)"] --> Monitor
    Store["Local SQLite draft comments & repo registry"] <--> Monitor
    Monitor --> Renderer["Existing Lens Renderer (Markdown / PlantUML / Mermaid / Source)"]
    Monitor --> UI["Local Web UI (Browser Window; optional Tauri v2 later)"]
    Renderer --> UI
```

- **Phase 1 (fast iteration):** Serve the UI from the loopback Rust daemon and
  open it in a standard browser or standalone browser app window (`--app=...`),
  avoiding native GUI packaging overhead while iterating on card density and
  review ergonomics.
- **Phase 2 (optional native shell):** Once the UI stabilizes, wrap the same
  Rust core and frontend in a thin Linux desktop shell (such as Tauri v2) for
  system tray status, desktop notifications when a card needs attention, and
  native window management.

## Explicit MVP Non-Goals

- No text editor, language server, or embedded terminal (a button to open the
  path in the user's editor or terminal is sufficient).
- No AI agent execution, LLM API integration, or chat interface inside Lens.
- No state files, tracking metadata, or required configuration committed inside
  target repositories.
- No mobile companion app, multi-machine sync, or plugin ecosystem in v1.

## Proposed Vertical Slices

1. **Slice 1 — Live Spec and Pre-PR Review Workbench (`lens review`):** Build
   the single-worktree workbench with Docs-first grouping (`docs/requirements/`,
   `docs/architecture/`, `docs/decisions/`, then Code & Tests), the 3-way view
   toggle (`Rendered (latest)` / `Diff vs. base` / `Delta since last look`),
   non-disruptive commit update banner with scroll/anchor/disclosure
   preservation, per-section reviewed tracking in local SQLite, anchored inline
   comments (`Blocker` / `Question` / `Nit`) with the **Draft → Published for
   Agent** safeguard, one-click **Export Review for Agent**, agent-callable
   `lens review export --json` / `--markdown` (published comments only), and
   checkpoint commit SHA tracking.
2. **Slice 2 — GitHub PR Sync and Review Submission:** Poll open PRs, CI
   checks, review threads, and remote commits via `gh` and background
   `git fetch` into `lens review`, and submit local review drafts to GitHub.
3. **Slice 3 — Multi-Project Essence Control Tower (`lens deck`) and "Needs My
   Call" Deck:** Register repositories with optional base-branch overrides,
   discover active worktrees, render the three Essence alpha state cards from
   Tier 1 and Tier 2 signals, link cards into `lens review` and the existing
   viewer, and surface pending human reviews, ready pre-PRs, and red CI cards
   in the top action deck.

## Settled Decisions

1. **Repository boundary:** `lens review` and `lens deck` live as subcommands
   inside `lens` (no separate sibling binary or upfront Cargo workspace split).
2. **Local checkouts only (v1):** Slice 2 and v1 are limited strictly to
   registered local repositories and worktrees; remote-only GitHub PRs with no
   local checkout are out of scope for v1.
3. **Base-branch resolution:** Resolve the diff base using this precedence
   chain: explicit `--base <ref>` flag → open GitHub PR `baseRefName` (Slice 2)
   → optional per-repo override in `~/.local/state/lens/` → Git remote `HEAD`
   (`refs/remotes/origin/HEAD`) → `main` / `master` fallback.
4. **Agent access boundary:** Slice 1 exposes agent-callable CLI export
   (`lens review export --json` / `--markdown`) gated on an explicit
   **Publish for Agent** state transition so unfinished draft comments remain
   private until ready. An optional thin Model Context Protocol (`MCP`) stdio
   adapter (`lens mcp`) is deferred beyond Slice 1.
