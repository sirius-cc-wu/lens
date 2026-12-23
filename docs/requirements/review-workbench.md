---
type: "Feature Specification"
title: "Live Spec and Pre-PR Review Workbench Requirements"
description: "Prescriptive black-box requirements, system sequence diagrams, and external operation contracts for lens review and published-comment CLI export."
id: "REQ-REVIEW-WORKBENCH"
status: "proposed"
tags: [requirements, specification, review-workbench, diff, comments, example-mapping]
generated: { by: "agent/thinker", at: "2026-12-23T20:10:00+08:00" }
---

# Live Spec and Pre-PR Review Workbench Requirements

Provenance: [PROP-MULTI-PROJECT-ESSENCE-REVIEW](../proposals/multi-project-essence-review-workbench.md) · [VISION](../../VISION.md)

## 1. Purpose, Scope & Terms

Reviewing long-form specs (`docs/requirements/`, `docs/architecture/`, `docs/decisions/`) while coding agents commit mid-review breaks down on hosted PR web pages: files must be closed and reopened, whole-file reviewed flags reset, scroll position is lost, and the latest change is buried in the full diff. `lens review` provides a local browser workbench for one Git working tree (`worktree`) over a local-only listener (`loopback`), reusing Lens's Markdown, YAML frontmatter, PlantUML, Mermaid, LaTeX math, and source rendering, paired with a CLI export for coding agents.

### Non-Goals

- No text editor, language server, embedded terminal, agent execution, LLM API, or chat UI.
- No GitHub PR sync, review submission, remote-only PR fetching, multi-project deck, or Model Context Protocol (`MCP`) server.
- No tracking files, review metadata, or config written inside any target repository.

### Terms

- **Base (`base`):** Branch or commit against which total worktree changes are compared.
- **Checkpoint (`checkpoint_sha`):** Last commit acknowledged by the reviewer for a `(worktree, branch)` context.
- **Delta view (`Delta since last look`):** Diff from `checkpoint_sha` to the displayed working-tree snapshot.
- **Section:** Optional preamble (frontmatter + leading text) or a heading (`#`–`######`) up to the next heading.
- **Draft / Published / Resolved comment:** Private `draft` (never exported), agent-visible `published`, or closed `resolved`.
- **Orphaned comment:** Saved comment whose anchored text or heading no longer matches the current document.

## 2. User Journey

Actors: **Reviewer** (human in browser) and **Coding Agent** (edits worktree, invokes `lens review export`).

1. Reviewer runs `lens review` in a worktree (optional path and `--base <REF>`).
2. Lens opens an isolated token-protected loopback session with changed files grouped Docs-first.
3. Reviewer reads via `Rendered (latest)`, `Diff vs. base`, or `Delta since last look`, marks sections `Reviewed`, and saves `draft` comments.
4. Coding agent saves or commits mid-review; Lens shows a sticky update bar without jumping scroll or discarding drafts.
5. Reviewer clicks `View Delta` or `Apply & Stay Here`; only modified sections flip to `Updated`.
6. Reviewer clicks `Publish for Agent` (and optionally `Mark Reviewed` to advance `checkpoint_sha`).
7. Coding agent runs `lens review export --json` (or `--markdown`) and receives only published comments.

## 3. Prescriptive Rules & Example Mapping

### R1: CLI Invocation, Worktree Validation & Session Isolation

`lens review [PATH] [--base <REF>]` must resolve `PATH` (defaulting to the current directory) to its containing Git worktree root, start or reuse the per-user background service for an isolated token-authenticated loopback session, print the URL to `stdout`, and leave existing `lens [TARGET]` sessions unchanged. `review` as the first positional argument after `lens` must select this subcommand (pass `./review` for a literal path named `review`). Every review HTTP request and live update stream must carry the valid session token; missing or invalid tokens must return `HTTP 401` before inspecting files or state. Missing/unreadable paths, non-worktree directories, bare repositories, and unresolvable `--base` references must exit non-zero with a diagnostic on `stderr` and open no session.

- **Ex 1.1 (Valid):** `lens review docs/requirements` in `/repos/app` binds to `/repos/app` and leaves an open `lens README.md` session unchanged.
- **Ex 1.2 (Literal `review` path):** `lens ./review` opens the path rather than the `review` subcommand.
- **Ex 1.3 (Missing/unreadable — fail):** `lens review /no/such/path` exits non-zero naming the path on `stderr`, opening no session.
- **Ex 1.4 (Non-worktree or bare repo — fail):** `lens review /tmp/plain` or a bare repo exits non-zero stating a Git worktree is required.
- **Ex 1.5 (Bad `--base` — fail):** `lens review --base bad-ref` exits non-zero naming `bad-ref`, opening no session.
- **Ex 1.6 (Bad/missing token — fail):** Requesting any review route or update stream without the valid token returns `HTTP 401` before reading files or state.

### R2: Deterministic Base Resolution & Diff Scope

Lens must resolve `base` in strict order:
1. `--base <REF>` CLI flag;
2. Optional user-local per-repo override (outside the repository);
3. `refs/remotes/origin/HEAD`;
4. `refs/remotes/origin/main`, then local `main`, then `refs/remotes/origin/master`, then local `master`.

An unresolvable Step 1 flag or stale Step 2 override must fail loudly (non-zero exit naming the ref and recommending updating the override or passing `--base <REF>`), never falling through silently. Missing all candidates, unborn `HEAD`, or unrelated histories (no `merge-base`) must exit non-zero with an actionable diagnostic. `Diff vs. base` must compare `merge-base(base, HEAD)` to the working tree (committed, staged, unstaged, and non-ignored visible untracked files, excluding `.git/` and Git-ignored files). Tracked dotfiles (e.g., `.github/workflows/ci.yml`) are included. Zero changes must still open an empty-review state naming `base`.

- **Ex 2.1 (`--base` > override):** Override `sirius` + `--base feat/s1` resolves to `feat/s1`.
- **Ex 2.2 (Override > `origin/HEAD`):** Override `sirius` + `origin/HEAD` = `origin/main` resolves to `sirius`.
- **Ex 2.3 (`origin/HEAD` > `main`):** No override + `origin/HEAD` = `origin/develop` + local `main` resolves to `origin/develop`.
- **Ex 2.4 (`origin/main` > local `main`):** No override, no `origin/HEAD`, both exist; resolves to `origin/main` so commits on local `main` appear in the diff.
- **Ex 2.5 (Empty diff):** Clean `main` matching `origin/main` opens showing `No changes relative to origin/main`.
- **Ex 2.6 (Stale override — fail):** Saved override `deleted-branch` exits non-zero naming `deleted-branch` without falling through to `origin/HEAD`.
- **Ex 2.7 (No base candidate — fail):** Only branch `trunk` with no override/`origin/HEAD` exits non-zero suggesting `--base <REF>`.
- **Ex 2.8 (Unborn `HEAD` — fail):** Repo with zero commits exits non-zero requiring at least one commit.
- **Ex 2.9 (Unrelated histories — fail):** `--base orphan` with no common ancestor exits non-zero naming the condition.

### R3: Docs-First Grouping & Containment Security

Changed files must be grouped into:
1. **Specs & Docs:** `docs/requirements/`, `docs/architecture/`, `docs/decisions/`, `docs/proposals/`, then other `.md`/`.markdown`/`.puml` (ordered by sub-category, then lexicographically).
2. **Code & Tests:** All other changed files (lexicographically).

Entries must show status (`added`, `modified`, `deleted`, or `renamed` with old path) and textual line counts (`+added / -removed`). Every content/diff request must verify the path stays inside the worktree root with no `..` traversal, no `.git/` segment, no symlink resolution, no untracked hidden file, no Git-ignored file, and no directory or non-regular special file (FIFO/socket/device); tracked dotfiles are permitted. Any violation must return `HTTP 404` without leaking existence, size, or contents. For authorized regular files, size > `2,097,152` bytes (2 MB) must return `HTTP 200` with an oversized notice (preceding binary inspection); files ≤ 2 MB containing NUL bytes or invalid UTF-8 must return `HTTP 200` with a binary notice.

- **Ex 3.1 (Grouping):** `docs/requirements/auth.md`, `docs/decisions/adr-001.md`, `README.md` appear in **Specs & Docs** before `app/service.rs`, `tests/app.rs` in **Code & Tests**.
- **Ex 3.2 (Renamed):** `docs/old.md` → `docs/requirements/new.md` shows `renamed` referencing `docs/old.md` in **Specs & Docs**.
- **Ex 3.3 (Traversal / `.git/` / ignored / untracked hidden — fail):** Requesting `../../etc/passwd`, `.git/config`, a Git-ignored file, or untracked `.env` returns `HTTP 404` with no metadata leak.
- **Ex 3.4 (Symlink or special file — fail):** Symlink (inside or outside worktree), directory, or FIFO returns `HTTP 404` without reading target content.
- **Ex 3.5 (Oversized > binary):** Authorized 10 MB binary returns `HTTP 200` oversized notice without reading past 2 MB or checking binary bytes.
- **Ex 3.6 (Binary ≤ 2 MB):** Authorized 120 KB PNG returns `HTTP 200` binary notice.

### R4: Three-Way View Mode & Checkpoint Fallback

Each changed file must offer:
1. **`Rendered (latest)`:** Formatted Markdown (frontmatter, PlantUML, Mermaid, KaTeX, source links), standalone PlantUML, or line-numbered source text from the displayed snapshot; deleted files show a deleted notice linking to `Diff vs. base`.
2. **`Diff vs. base`:** Full `R2` diff (`merge-base(base, HEAD)` through displayed snapshot).
3. **`Delta since last look`:** Diff from `checkpoint_sha` to the displayed snapshot (including uncommitted/untracked edits).

On first open for a context with no `checkpoint_sha`, Lens must initialize `checkpoint_sha` to current `HEAD`. If a saved `checkpoint_sha` is unreachable (e.g., after rebase/amend/GC), Lens must still open, show a non-blocking unreachable-checkpoint notice, and fall back to `Diff vs. base` until whole-review `Mark Reviewed` saves a reachable checkpoint.

- **Ex 4.1 (First open dirty):** At `aaa1111` with an uncommitted edit, `checkpoint_sha` initializes to `aaa1111`; `Delta since last look` shows only that edit.
- **Ex 4.2 (Mid-review commit):** At `checkpoint_sha` = `aaa1111`, commit `bbb2222` edits 2 lines in `§2`; `Delta` shows only those 2 lines.
- **Ex 4.3 (Deleted file):** `Rendered (latest)` displays a deleted notice with a control for `Diff vs. base`.
- **Ex 4.4 (Unreachable checkpoint — fail fallback):** After rebase replaces `old9999`, workbench opens with a warning and falls back to `Diff vs. base`.

### R5: Non-Disruptive Live Updates & Context Preservation

Lens must watch the worktree for committed, staged, unstaged, and untracked changes and coalesce rapid bursts. New changes arriving after the displayed snapshot must **not** auto-reload, move scroll position, collapse `<details>`, or discard unsaved comment text; Lens must show a sticky update bar (short `HEAD` SHA if moved, `+added / -removed`, changed section/file count) with:
- **`View Delta`:** Applies the latest snapshot and switches to `Delta since last look`.
- **`Apply & Stay Here`:** Applies the latest snapshot in place, restoring scroll offset, heading anchor, open `<details>`, and unsaved drafts (falling back cleanly to the nearest surviving parent heading or top if the anchored heading was deleted).

On transient stream disconnect, the current view and draft editor must remain usable with graceful reconnection and no reload loop.

- **Ex 5.1 (Commit while reading §3):** Agent commits `bbb2222` editing §1; viewport stays at §3 with disclosure and draft intact and sticky bar `New commit bbb2222 (+12 / -3 in 1 section) — [View Delta] [Apply & Stay Here]`.
- **Ex 5.2 (Apply preserves context):** `Apply & Stay Here` updates content to `bbb2222` while keeping §3, open PlantUML disclosure, and draft text.
- **Ex 5.3 (Deleted anchor fallback):** Deleting `§3.2` lands cleanly on `§3` (or document top) with zero errors.
- **Ex 5.4 (Burst coalescing):** 5 rapid saves in 200 ms produce one consolidated banner update.
- **Ex 5.5 (Stream disconnect — fail resilience):** Brief disconnect leaves view and drafts usable and resumes cleanly upon reconnect.

### R6: Per-Section Reviewed Tracking & `checkpoint_sha` Semantics

Markdown files must be partitioned into deterministic sections (optional preamble + each `#`–`######` heading, disambiguated by structural path and occurrence index) with normalized content hashes stored outside the repository. Transitions: unmarked → `Unreviewed`; marked and hash matches → `Reviewed`; previously reviewed and hash changed → `Updated` (untouched siblings stay `Reviewed`); added → `Unreviewed`; removed → omitted cleanly.

Per-section and per-file `Mark Reviewed` must hash against the **currently displayed snapshot** (never an unapplied commit pending in the update bar) and must **not** advance the worktree-wide `checkpoint_sha`. `View Delta` and `Apply & Stay Here` must **not** advance `checkpoint_sha` or alter reviewed states. Only explicit **whole-review `Mark Reviewed`** may advance `checkpoint_sha` to the displayed snapshot's `HEAD` (never an unapplied commit); any uncommitted edits present remain visible in `Delta since last look` relative to `checkpoint_sha`. Invalid scope or unknown section keys must return `HTTP 400`; unauthorized file paths must return `HTTP 404`.

- **Ex 6.1 (Targeted invalidation):** §1–§3 are `Reviewed`; agent edits §2. After applying, §1 and §3 stay `Reviewed`, §2 shows `Updated`.
- **Ex 6.2 (Duplicate headings):** Marking `Rule 1 > Examples` leaves `Rule 2 > Examples` `Unreviewed`.
- **Ex 6.3 (`View Delta` preserves checkpoint):** Viewing `bbb2222` via `View Delta` leaves `checkpoint_sha` at `aaa1111` and edited sections `Updated`.
- **Ex 6.4 (Per-file `Mark Reviewed` preserves sibling delta):** Commit `bbb2222` edits File A and File B. Marking File A reviewed leaves `checkpoint_sha` at `aaa1111` so File B's `Delta` stays intact.
- **Ex 6.5 (Whole-review `Mark Reviewed` with dirty tree):** At displayed clean `HEAD` `bbb2222`, whole-review `Mark Reviewed` advances `checkpoint_sha` to `bbb2222`. If an uncommitted edit exists in File C at `bbb2222`, `checkpoint_sha` becomes `bbb2222` and File C's uncommitted edit remains shown in `Delta`.
- **Ex 6.6 (Invalid scope/key or unauthorized path — fail):** Submitting unknown section key returns `HTTP 400`; path `../x.md` returns `HTTP 404`.

### R7: Anchored Comments & Draft → Published Lifecycle

Comments attach to a Markdown section anchor (file path, heading path/occurrence key, optional snippet) or a line range (`file path`, `start_line`, `end_line` with `1 <= start_line <= end_line`, `side` in `old`/`new`, optional snippet), with severity (`Blocker`, `Question`, `Nit`), non-empty trimmed body, and state (`draft`, `published`, or `resolved`). Every new comment must start as `draft`. Allowed transitions: `edit` on `draft` only; `delete` on `draft` only; `publish` (`draft` → `published`, recording snapshot SHA + snippet); `resolve` (`published` → `resolved`). Illegal transitions (e.g., resolving a `draft` or editing a `published`/`resolved` comment) must return `HTTP 409`. On subsequent updates, unmatched comments must remain visible as `orphaned` with original anchor, snippet, severity, and body intact. Empty/whitespace bodies, invalid severities, or malformed line ranges must return `HTTP 400`; unauthorized anchor paths (outside worktree, `.git/`, symlink, ignored, untracked hidden, non-regular) must return `HTTP 404`.

- **Ex 7.1 (`draft` default):** New `Blocker` on `docs/requirements/auth.md` §2 starts `draft` and is excluded from export.
- **Ex 7.2 (Publish unlocks export):** `Publish for Agent` transitions `draft` → `published` with snapshot SHA; export now includes it.
- **Ex 7.3 (Orphaned comment):** Published comment on `lib/auth.rs:40-45` (`check_expiry(token)`) survives deletion of lines 35–50 with badge `orphaned`.
- **Ex 7.4 (Empty body — fail):** `""` or `"   \n  "` returns `HTTP 400`.
- **Ex 7.5 (Bad severity/range — fail):** Severity `Critical` or `start_line = 20, end_line = 10` returns `HTTP 400`.
- **Ex 7.6 (Unauthorized anchor — fail):** `../outside.md` or `.git/config` returns `HTTP 404`.
- **Ex 7.7 (Illegal transition — fail):** Resolving a `draft` comment or editing a `published` comment returns `HTTP 409`.

### R8: Deterministic Export — UI & CLI (`lens review export`)

The UI must provide one-click `Export Review for Agent`, and the CLI must provide:

```text
lens review export [PATH] [--json | --markdown] [--include-resolved]
```

`export` as the first positional argument after `lens review` selects this subcommand (pass `./export` for a literal path named `export`). `--json` and `--markdown` are mutually exclusive; omitting both must default to `--markdown`. Passing both must exit non-zero on `stderr` with empty `stdout`. Exports must contain **only `published` comments** (plus `resolved` only with `--include-resolved`); **`draft` comments must never appear regardless of flags.** Ordering must be deterministic: severity (`Blocker` → `Question` → `Nit`), then file path (lexicographical), then same-file anchor position (**active section-anchored** in document order, then **active line-range** by `start_line`, `end_line`, `old` before `new`, then **`orphaned`** by original anchor key/line), then creation timestamp. Each entry must include ID, severity, state, file path, anchor, snippet (if any), snapshot SHA (if recorded), body, and `orphaned` flag. CLI export must work offline (browser closed, background service stopped) and exit `0` when empty (`{"schema_version":1,"worktree":"...","comments":[]}` for JSON; `No published review comments.` for Markdown). Invalid flags, missing/unreadable paths, non-worktree paths, or unreadable/corrupted local state must exit non-zero with a diagnostic on `stderr` and empty `stdout`.

- **Ex 8.1 (Draft exclusion & mixed ordering):** State has 2 `draft`, 1 `published` `Nit` (section), 1 `published` `Blocker` (line 10), 1 `published` `Blocker` (section §1), 1 `published` `Blocker` (orphaned), and 1 `resolved` `Question`. `--json` exits `0` emitting `[Blocker §1, Blocker line 10, Blocker orphaned, Nit]` (no drafts or resolved).
- **Ex 8.2 (`--include-resolved`):** Same state with `--json --include-resolved` adds the resolved `Question` and still omits both drafts.
- **Ex 8.3 (Default format & offline):** After `lens stop`, `lens review export` defaults to Markdown and exits `0`.
- **Ex 8.4 (Empty export):** Zero published comments exits `0` with empty `comments: []` (JSON) or `No published review comments.` (Markdown).
- **Ex 8.5 (Conflicting/invalid flag — fail):** Passing `--json --markdown` or `--yaml` exits non-zero on `stderr`, empty `stdout`.
- **Ex 8.6 (Non-worktree path — fail):** `lens review export /tmp/plain` exits non-zero on `stderr`, empty `stdout`.
- **Ex 8.7 (Missing path or corrupt state — fail):** `lens review export /no/such/path` or unreadable/corrupted state file exits non-zero on `stderr`, empty `stdout`.

### R9: Zero Repo Pollution & State Isolation

Lens must never create, modify, or delete any file inside the target worktree or `.git/`. All persistent review state must live in the user-local state directory outside the repository with owner-only permissions where supported. State must be keyed strictly by `(canonical worktree path, branch ref name)` for named branches and `(canonical worktree path, "HEAD@detached")` for detached `HEAD`, isolating parallel worktrees and branches (while keeping commits on detached `HEAD` in one context). If the state directory cannot be created or written, Lens must exit non-zero with an actionable diagnostic and must **never** fall back to writing inside the repository.

- **Ex 9.1 (Clean repo):** After review, section marks, publish, and export, `git status` and `.git/` show zero Lens-created changes.
- **Ex 9.2 (Parallel worktrees):** Publishing in `/repos/app.worktrees/feat-a` leaves `/repos/app` (`main`) export empty.
- **Ex 9.3 (Detached `HEAD` continuity):** Committing on detached `HEAD` stays inside `HEAD@detached` without triggering a false branch-switch reset.
- **Ex 9.4 (Unwritable state dir — fail):** Read-only state directory causes non-zero exit with diagnostic and zero repo writes.

### R10: Cross-Rule Races & Lifecycle

1. **Commit racing with `Publish for Agent` or `Mark Reviewed`:** `Publish for Agent` must capture an immutable snapshot reference (SHA, anchor, snippet) at publish time; concurrent commits must trigger re-anchoring/`orphaned` checks on update without dropping comments. `Mark Reviewed` must advance `checkpoint_sha` only to the **displayed snapshot's `HEAD`**, never an unseen concurrent commit.
2. **Branch switch mid-session:** Switching branches (or between a named branch and detached `HEAD`) must display a non-blocking banner naming old and new contexts, keep the old context's state untouched, and offer `Switch Review Context`. Switching must re-run `R2` base resolution (keeping explicit CLI `--base` if supplied) and load the new context's isolated state; if no common ancestor exists with that base, display an inline error without corrupting either context.
3. **Concurrent browser tabs:** Persisted updates must sync across tabs for the same worktree without overwriting another tab's unsaved draft editor. Concurrent identical `publish`+`publish` or `resolve`+`resolve` must be idempotent (`HTTP 200`); conflicting stale-version mutations (e.g., `edit` racing with `publish`/`delete`) must return `HTTP 409` with a conflict notice and zero duplicate records.
4. **`lens stop` mid-session:** Must drain in-flight requests within a bounded grace period, release listeners and watchers, persist all saved drafts/published comments/hashes/checkpoints, and restore them on next `lens review`.

- **Ex 10.1 (Commit vs `Publish`):** Publishing §2 at `aaa1111` while agent commits `bbb2222` keeps the comment `published` at `aaa1111`, alerts `bbb2222`, and re-anchors (or marks `orphaned`) on apply.
- **Ex 10.2 (Commit vs `Mark Reviewed`):** Reviewer sees `aaa1111` while `bbb2222` waits unapplied; whole-review `Mark Reviewed` advances `checkpoint_sha` to `aaa1111` (not `bbb2222`), preserving `bbb2222` in `Delta`.
- **Ex 10.3 (Branch switch):** `git switch feat-b` during `feat-a` review keeps `feat-a` state untouched and shows `Branch changed from feat-a to feat-b — [Switch Review Context]`.
- **Ex 10.4 (Two tabs — sync & conflict):** Tab A's unsaved §2 draft stays intact when Tab B reviews §1. If Tab A tries to edit a draft that Tab B just published, Tab A receives `HTTP 409` with a conflict notice and zero duplicate records.
- **Ex 10.5 (`lens stop` durability):** Stop and reopen restores exact drafts, published comments, `checkpoint_sha`, and section states.

## 4. System Sequence Diagrams

### SSD-RW-1: Open, Mid-Review Commit & Delta Review

```mermaid
sequenceDiagram
    actor Reviewer
    participant Browser
    participant Lens
    actor Agent

    Reviewer->>Lens: lens review with optional path and base
    Lens-->>Reviewer: Print authenticated loopback URL
    Reviewer->>Browser: Open URL with session token
    Browser->>Lens: Request workbench and Docs-first file list
    Lens-->>Browser: Return grouped files, checkpoint, and section states
    Reviewer->>Browser: Mark section 1 Reviewed
    Browser->>Lens: Persist section 1 hash for displayed snapshot
    Lens-->>Browser: Confirm section 1 Reviewed

    Agent->>Lens: Save or commit edit in worktree
    Lens-->>Browser: Push coalesced update notification
    Browser-->>Reviewer: Show sticky banner with View Delta and Apply & Stay Here
    Reviewer->>Browser: Click View Delta
    Browser->>Lens: Request delta from checkpoint to latest snapshot
    Lens-->>Browser: Return delta without advancing checkpoint
    Reviewer->>Browser: Click whole-review Mark Reviewed
    Browser->>Lens: Advance checkpoint to displayed HEAD
    Lens-->>Browser: Confirm updated checkpoint and section states
```

### SSD-RW-2: Draft Comment, Publish & Agent CLI Export

```mermaid
sequenceDiagram
    actor Reviewer
    participant Browser
    participant Lens
    actor Agent

    Reviewer->>Browser: Create Blocker comment on section 2
    Browser->>Lens: Save comment in draft state
    Lens-->>Browser: Confirm draft saved

    Agent->>Lens: lens review export --json
    Lens-->>Agent: Exit 0 with empty comments array

    Reviewer->>Browser: Click Publish for Agent
    Browser->>Lens: Transition draft to published with snapshot SHA
    Lens-->>Browser: Confirm published state

    Agent->>Lens: lens review export --json
    Lens-->>Agent: Exit 0 with deterministic JSON of published comments
```

## 5. External Operation Contracts

| ID | Operation | Preconditions | Postconditions | Failures |
|---|---|---|---|---|
| `OC-RW-1` | `open_review_workbench(path?, base?)` | Non-bare Git worktree with ≥1 commit; writable state dir; resolvable `base` sharing common ancestor with `HEAD`. | Isolated token session active; `checkpoint_sha` initialized to `HEAD` if absent (or unreachable warning + fallback); Docs-first list ready; other sessions unchanged. | Non-zero exit on `stderr`: bad path, non-worktree/bare, unborn `HEAD`, bad `--base`/stale override/no base, unrelated histories, unwritable state dir. |
| `OC-RW-2` | `apply_worktree_update(token, mode)` | Valid token; newer snapshot pending. | Returns updated view (`Rendered`, `Diff vs. base`, or `Delta`); updates section statuses and comment re-anchor/`orphaned` flags; never advances `checkpoint_sha`. | `HTTP 401` bad token; `HTTP 404` disallowed path (traversal, `.git/`, symlink, ignored, untracked hidden, non-regular); fallback to `Diff vs. base` if checkpoint unreachable. |
| `OC-RW-3` | `mark_reviewed(token, scope)` | Valid token; valid `scope` (section/file/whole-review); authorized path. | Hashes targeted sections from **displayed snapshot** as `Reviewed`; only whole-review scope advances `checkpoint_sha` to displayed `HEAD`; syncs across tabs. | `HTTP 401` bad token; `HTTP 400` invalid scope or section key; `HTTP 404` unauthorized path. |
| `OC-RW-4` | `mutate_review_comment(token, action)` | Valid token; authorized anchor path; non-empty body on create/edit; valid severity and range (`1 <= start <= end`). | Create → `draft`; `edit`/`delete` on `draft` only; `publish` → `published` with snapshot SHA/snippet (idempotent); `resolve` → `resolved` (idempotent); persisted and synced across tabs. | `HTTP 401` bad token; `HTTP 400` empty body/bad severity/bad range; `HTTP 404` unauthorized anchor; `HTTP 409` illegal transition or stale concurrent mutation. |
| `OC-RW-5` | `export_published_review(path?, format?, include_resolved)` | Git worktree path; `format` omitted (`markdown`), `markdown`, or `json` (mutually exclusive). | Reads local state offline; outputs strictly `published` (plus `resolved` if flagged) in deterministic `R8` order; never outputs `draft`; exits `0`. | Non-zero exit on `stderr` + empty `stdout`: invalid/conflicting format, missing/unreadable path, non-worktree, unreadable/corrupt state. |
