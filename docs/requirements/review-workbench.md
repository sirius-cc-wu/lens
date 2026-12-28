---
type: "Feature Specification"
title: "Live Spec and PR Review Workbench Requirements"
description: "Prescriptive black-box requirements, system sequence diagrams, and external operation contracts for the rendered lens review workbench, Docs-first changed-file sidebar, section and source-line comments, and published-comment CLI export."
id: "REQ-REVIEW-WORKBENCH"
status: "accepted"
verified: { by: "human:sirius", at: "2026-12-28" }
tags: [requirements, specification, review-workbench, comments, example-mapping]
generated: { by: "agent/thinker", at: "2026-12-27T22:05:00+08:00" }
---

# Live Spec and PR Review Workbench Requirements

Provenance: [PROP-MULTI-PROJECT-ESSENCE-REVIEW](../proposals/multi-project-essence-review-workbench.md) · [PROP-AGENT-PUSHED-CARD-INBOX](../proposals/agent-pushed-card-inbox-and-mobile-pwa.md) · [VISION](../../VISION.md)
Companion Specifications: [REQ-REVIEW-CHANGE-DIFF](review-workbench/change-diff.md) (`R10`–`R11`) · [REQ-REVIEW-MOBILE-VIEWING](review-workbench/mobile-viewing.md) (`R12`–`R13`)

## 1. Purpose, Scope & Terms

Reviewing long-form rendered specs (`docs/requirements/`, `docs/architecture/`, `docs/decisions/`) while coding agents commit mid-review breaks down on hosted pull-request (`PR`) web pages: files must be closed and reopened, whole-file reviewed flags reset, and scroll position is lost. `lens review` provides a local browser workbench for one Git working tree (`worktree`) over a local-only listener (`loopback`), displaying changed files in a Docs-first sidebar, rendering each file natively (formatted Markdown with PlantUML/Mermaid/KaTeX math, standalone PlantUML, or line-numbered source), tracking per-section `Reviewed`/`Updated` state, and exporting published comments for coding agents.

### Non-Goals

- No side-by-side line diff or commit-delta view (single-column base-to-working-tree diffs are specified in [REQ-REVIEW-CHANGE-DIFF](review-workbench/change-diff.md)).
- No text editor, language server, embedded terminal, agent execution, LLM API, or chat UI.
- No GitHub PR sync, review submission, remote-only PR fetching, multi-project deck, or `MCP` server.
- No tracking files, review metadata, or config written inside any target repository.

### Terms

- **Base (`base`):** Branch or commit defining which files changed in the worktree.
- **Snapshot (`snapshot_id`):** Immutable server-assigned ID for one `(HEAD SHA, working-tree content)` state.
- **Section:** Optional preamble (frontmatter + leading text) or a Markdown heading (`#`–`######`, outside fenced code blocks) up to the next heading.
- **Draft / Published comment:** Private `draft` (never exported) or agent-visible `published`.
- **Orphaned comment:** Saved comment whose anchored heading, source line(s), or file was later changed or removed.

## 2. User Journey

Actors: **Reviewer** (browser) and **Coding Agent** (edits worktree, invokes `lens review export`).

1. Reviewer runs `lens review [PATH] [--base <REF>]` in a Git worktree.
2. Lens opens an isolated token-protected loopback session with changed files listed Docs-first.
3. Reviewer inspects files natively (clicking relative links for unchanged files when needed), marks Markdown sections `Reviewed`, and saves `draft` comments on headings, source lines (`#L42` / `#L42-L60`), or whole files.
4. Coding agent saves or commits mid-review; Lens shows a sticky update bar without moving scroll or discarding drafts.
5. Reviewer clicks `Apply & Stay Here`; only edited sections flip to `Updated`.
6. Reviewer clicks `Publish for Agent`; coding agent runs `lens review export --json` (or `--markdown`) to read published comments only.

## 3. Prescriptive Rules & Example Mapping

### R1: CLI Invocation, Worktree Validation & Session Isolation

`lens review [PATH] [--base <REF>]` must resolve `PATH` (default: current directory) to its Git worktree root, start or reuse the per-user background service for an isolated token-authenticated loopback session, print the URL to `stdout`, and leave existing `lens [TARGET]` sessions unchanged. `review` as the first positional arg after `lens` must select this subcommand (`./review` targets a literal path). Every HTTP request and update stream must carry the valid session token; missing/invalid tokens must return `HTTP 401` before inspecting files or state. Missing/unreadable paths, non-worktree dirs, bare repos, and unresolvable `--base` refs must exit non-zero on `stderr` and open no session.

- **Ex 1.1:** `lens review docs/requirements` in `/repos/app` binds to `/repos/app`, leaving `lens README.md` unchanged.
- **Ex 1.2:** `lens ./review` opens the literal path instead of the subcommand.
- **Ex 1.3 (fail):** `lens review /no/such/path` exits non-zero naming the path on `stderr`.
- **Ex 1.4 (fail):** `lens review /tmp/plain` or a bare repo exits non-zero requiring a Git worktree.
- **Ex 1.5 (fail):** `lens review --base bad-ref` exits non-zero naming `bad-ref`.
- **Ex 1.6 (fail):** Any review route or stream without the valid token returns `HTTP 401`.

### R2: Deterministic Base Resolution & Changed-File Scope

Lens must resolve `base` in strict order: (1) `--base <REF>`, (2) `refs/remotes/origin/HEAD`, (3) `refs/remotes/origin/main` → `refs/heads/main` → `refs/remotes/origin/master` → `refs/heads/master`. Unresolvable `--base` must fail loudly without fallthrough. Missing all candidates, unborn `HEAD`, or unrelated histories (no `merge-base`) must exit non-zero on `stderr`. Changed files must cover `merge-base(base, HEAD)` through the current working tree (committed, staged, unstaged, non-ignored visible untracked files, and tracked dotfiles), excluding `.git/`, untracked Git-ignored files, symlinks, and Git submodules. Zero changes must open an empty list naming `base`.

- **Ex 2.1:** `origin/HEAD` = `origin/main` + `--base feat/s1` resolves to `feat/s1`.
- **Ex 2.2:** `origin/HEAD` = `origin/develop` + local `main` resolves to `origin/develop`.
- **Ex 2.3:** No `origin/HEAD`, both exist: `origin/main` beats local `main`.
- **Ex 2.4:** Clean `main` matching `origin/main` shows `No changed files relative to origin/main`.
- **Ex 2.5 (fail):** Only branch `trunk` with no `--base`/`origin/HEAD` exits non-zero suggesting `--base <REF>`.
- **Ex 2.6 (fail):** Repo with zero commits exits non-zero requiring at least one commit.
- **Ex 2.7 (fail):** `--base orphan` with no common ancestor exits non-zero.

### R3: Docs-First Sidebar, Native View & Containment

The sidebar must group changed files into: (1) **Specs & Docs** (`docs/requirements/`, `docs/architecture/`, `docs/decisions/`, `docs/proposals/`, then other `.md`/`.markdown`/`.puml`, sorted by sub-category then lexicographically), and (2) **Code & Tests** (remaining files, lexicographically), each showing status (`added`, `modified`, `deleted`, or `renamed` with old path). Selecting a file must open its native view from the displayed snapshot: rendered Markdown (with relative links allowing inspection of unchanged repo files), standalone PlantUML (with **`Diagram`** and **`Source`** modes), or line-numbered HTML-escaped source (`L1..Ln`), subject to the base-change highlighting and single-column default `Diff` / `Full File` presentation rules in [REQ-REVIEW-CHANGE-DIFF](review-workbench/change-diff.md) (`R10`–`R11`). Deleted changed files must return `HTTP 200` with a deleted-file notice. Every content/source request must enforce containment inside the worktree root with no `..` traversal, `.git/` segment, symlink, untracked hidden path component, untracked Git-ignored file, directory, or special file (FIFO/socket/device); tracked dotfiles and tracked files matching `.gitignore` are permitted. Violations, nonexistent non-deleted paths, and unreadable regular files must return `HTTP 404` without leaking existence, size, or contents. Authorized regular files > `2,097,152` bytes (2 MB) must return `HTTP 200` oversized notice (preceding binary checks); ≤ 2 MB files with NUL bytes or invalid UTF-8 must return `HTTP 200` binary notice.

- **Ex 3.1:** `docs/requirements/auth.md`, `docs/decisions/adr-001.md`, `README.md` precede `app/service.rs`, `tests/app.rs`.
- **Ex 3.2:** `docs/old.md` → `docs/requirements/new.md` shows `renamed`; deleted changed file returns `HTTP 200` deleted notice.
- **Ex 3.3:** Clicking a link to unchanged `docs/glossary.md` or `lib/auth.rs#L12` opens it natively without adding it to the sidebar.
- **Ex 3.4 (fail):** `../../etc/passwd`, `.git/config`, untracked `.env`/`.hidden/x.md`, untracked ignored file, missing non-deleted path, or unreadable file returns `HTTP 404`.
- **Ex 3.5 (fail):** Symlink, directory, or FIFO returns `HTTP 404` without reading target content.
- **Ex 3.6:** Authorized 10 MB binary returns `HTTP 200` oversized notice without reading past 2 MB.
- **Ex 3.7:** Authorized 120 KB PNG returns `HTTP 200` binary notice.

### R4: Non-Disruptive Live Updates & Context Preservation

Lens must watch the worktree for committed, staged, unstaged, and untracked changes, coalescing rapid bursts into a new `snapshot_id`. Incoming changes must **not** auto-reload, move scroll, collapse `<details>`, or discard unsaved drafts; Lens must show a sticky bar (short `HEAD` SHA if moved, changed file/section count) with **`Apply & Stay Here`**, which refreshes to the latest snapshot in place while restoring scroll offset, active heading/`#L` anchor (falling back to nearest surviving parent or top if deleted), open `<details>`, and unsaved draft text. Stream disconnects must leave the view and drafts usable and reconnect without reload loops.

- **Ex 4.1:** Agent commits `bbb2222` editing §1 while reviewer reads §3; viewport/disclosure/draft stay intact and bar shows `New commit bbb2222 (1 file, 1 section updated) — [Apply & Stay Here]`.
- **Ex 4.2:** `Apply & Stay Here` loads `bbb2222` preserving §3, open PlantUML disclosure, and draft text.
- **Ex 4.3:** Deleting `§3.2` lands cleanly on `§3` (or document top) with zero errors.
- **Ex 4.4:** 5 saves in 200 ms produce one consolidated banner update.
- **Ex 4.5 (fail resilience):** Brief disconnect leaves view and drafts usable and resumes on reconnect.

### R5: Per-Section Reviewed Tracking

Markdown files must be partitioned into sections (optional preamble + `#`–`######` headings outside fenced code blocks, keyed by structural path + occurrence index). Section hashes must normalize `CRLF` → `LF`, trim trailing line whitespace, and hash the heading line plus body text. Persisted transitions: unmarked → `Unreviewed`; marked & matching hash → `Reviewed`; marked & changed hash → `Updated` (untouched siblings stay `Reviewed`); added → `Unreviewed`; removed → omitted cleanly; unmarking a `Reviewed` or `Updated` section removes its stored section hash and returns it to `Unreviewed` (idempotent `HTTP 200` if already `Unreviewed`); unmarking a file clears all stored section hashes for that file and returns every section to `Unreviewed` (idempotent `HTTP 200` if already all `Unreviewed`, including a zero-section empty Markdown file). Section and file reviewed toggles must take `(path, scope, snapshot_id, reviewed)` where `reviewed` is a boolean defaulting to `true` when omitted, validated strictly against that **displayed snapshot** (returning `HTTP 409` if `snapshot_id` is unknown/expired or the branch is frozen). When `reviewed` is `true`, Lens must persist normalized section hash(es) from the displayed snapshot; when `reviewed` is `false`, Lens must remove the matching stored section hash(es). `Apply & Stay Here` must **not** mutate reviewed states. Non-boolean `reviewed` values, invalid `scope` (including non-Markdown, deleted, oversized, or binary files), or unknown section keys must return `HTTP 400` for both `reviewed = true` and `reviewed = false`; unauthorized paths must return `HTTP 404`.

All section and file reviewed toggle controls must be disabled whenever the branch is frozen (`R9.2`). Otherwise, on an `Unreviewed` or `Updated` section the control must be enabled and show **`Mark Reviewed`** (`aria-pressed="false"`), and on a `Reviewed` section it must be enabled and show **`Mark Unreviewed`** (`aria-pressed="true"`). On a Markdown file with zero sections the file control must be disabled and show **`Mark File Reviewed`** (`aria-pressed="false"`); on a Markdown file with at least one section where all sections are `Reviewed` it must be enabled and show **`Mark File Unreviewed`** (`aria-pressed="true"`); otherwise it must be enabled and show **`Mark File Reviewed`** (`aria-pressed="false"`).

On Markdown files with at least one section, the sticky file header must provide **`Unreviewed Only`** (toggle, `aria-pressed`) hiding `Reviewed` sections without mutating persisted state (showing a calm inline status notice with a **`Show All Sections`** action when filtering hides all sections) and **`Next Unreviewed`** (jumping smoothly to and focusing the next visible `Unreviewed` or `Updated` section unobstructed below the sticky header, wrapping around, and disabled when zero visible unreviewed/updated sections remain). Both controls must compose cleanly with `Changed Only` (`R10`), preserve `Unreviewed Only` across `Apply & Stay Here` (`R4`), reset when navigating to another file, and auto-disable `Unreviewed Only` when following a `#heading` deep-link into a hidden `Reviewed` section.

For visual hierarchy, `Reviewed` sections must visually recede (subtle `Reviewed` badge and softened body contrast that restores full contrast on hover or focus-within) while `Unreviewed` and `Updated` sections remain at full contrast with prominent status badges—never muting `unchanged` unreviewed sections (`R10`).

- **Ex 5.1:** §1–§3 are `Reviewed`; agent edits §2. After apply, §1 and §3 stay `Reviewed`, §2 shows `Updated`.
- **Ex 5.2:** Marking `Rule 1 > Examples` leaves `Rule 2 > Examples` `Unreviewed`.
- **Ex 5.3:** Applying `bbb2222` leaves edited reviewed sections `Updated` until explicitly marked `Reviewed`.
- **Ex 5.4 (fail):** For either `reviewed = true` or `reviewed = false`, unknown section key or invalid `scope` (e.g., `scope` on `lib/auth.rs` or deleted `.md`), or any non-boolean `reviewed` value (such as `"yes"` or `1`), returns `HTTP 400`; `../x.md` returns `HTTP 404`; unknown or expired `snapshot_id` or frozen branch returns `HTTP 409`.
- **Ex 5.5 (Undo / Unmark section & file):** Clicking `Mark Unreviewed` on a `Reviewed` §1 removes its stored hash, flips §1 back to `Unreviewed`, persists across reload, and syncs across open tabs (`R9.3`); after marking all sections `Reviewed`, the file control reads `Mark File Unreviewed` and clicking it returns every section to `Unreviewed`; unmarking an `Updated` section clears its stale hash to `Unreviewed`; unmarking an already `Unreviewed` section or file returns `HTTP 200` idempotently.
- **Ex 5.6 (Unreviewed Only filter, Next Unreviewed jump & quiet Reviewed):** With §1 `Reviewed`, §2 `Unreviewed`, and §3 `Unreviewed`, §1's body renders softened with a quiet `Reviewed` badge while §2 and §3 remain at full contrast with crisp `Unreviewed` badges; toggling **`Unreviewed Only`** hides §1; clicking **`Next Unreviewed`** jumps to and focuses §2 then §3 below the sticky header; marking §2 and §3 `Reviewed` disables **`Next Unreviewed`**, shows `All sections in this file are reviewed.` with **`Show All Sections`**, and clicking **`Show All Sections`** reveals all three sections; toggling `Unreviewed Only` alongside `Changed Only` (`R10`) shows `No changed sections remain unreviewed.` when only unchanged unreviewed sections remain; navigating to another file resets `Unreviewed Only` to `false`; following a `#heading` link into a hidden `Reviewed` section auto-disables `Unreviewed Only`.

### R6: Anchored Comments & Draft → Published → Resolved Lifecycle

Every comment must store: `id`, `created_at` (RFC 3339 UTC), `severity` (`Blocker` | `Question` | `Nit`), `state` (`draft` | `published`), `resolved` (boolean, default `false`; pre-existing persisted records lacking `resolved` load as `false`), trimmed non-empty `body`, `anchor` (`section`: `path`, `heading_path[]`, `occurrence`; `lines`: `path`, `start_line`, `end_line` with `1 <= start_line <= end_line`; or `file`: `path`), baseline `anchor_hash` and `snippet` captured from the displayed snapshot at create time, and `snapshot_sha` (displayed snapshot `HEAD` SHA, always recorded on `publish`). Baseline hashing and snippets must be: `section` uses the `R5` normalized section hash and heading/leading text snippet; `lines` hashes `CRLF` → `LF` normalized `start_line..=end_line` content with those lines as `snippet`; `file` stores `anchor_hash = null` and `snippet = null`. Valid anchor-kind × file-type pairings: `section` on Markdown only; `lines` on non-Markdown regular text files only; `file` on non-Markdown regular files only. Comments must start `draft` (never exported). Allowed transitions: `edit`/`delete` on `draft` only; `publish` (`draft` → `published`, repeated `publish` on `published` is idempotent `HTTP 200` preserving original `snapshot_sha`/`snippet`); resolution toggle taking `(id, resolved)` where `resolved` is a **required boolean** (`true` resolves a `published` comment; `false` reopens it; repeated `true` on already-resolved or `false` on already-unresolved is idempotent `HTTP 200` with no state mutation). Omitted, `null`, or non-boolean `resolved` on a resolution toggle, or supplying `resolved` on `create`/`edit`, must return `HTTP 400`. Resolving or reopening must not mutate `snapshot_sha`, `snippet`, `anchor`, `body`, `severity`, or `created_at`; `orphaned` evaluation still runs on snapshot apply. Illegal transitions (`edit`/`delete` on any `published` comment, resolution toggle on a `draft` comment, or any mutation while branch-frozen) must return `HTTP 409`. A retained prior displayed `snapshot_id` must remain valid until evicted/expired; an unknown or expired `snapshot_id` on create/publish must return `HTTP 409`. When a later snapshot deletes or makes unauthorized/unreadable the file, or mismatches `anchor_hash` (changed/removed heading or source lines), the comment must stay visible and exportable (while unresolved) as `orphaned` with original anchor, snippet, severity, and body intact (`file` comments orphan only on deletion or unreadable/unauthorized file). In the UI, `resolved` comments must collapse out of the active inline view (remaining inspectable under a **`Show Resolved (N)`** toggle with a **`Reopen`** action), and resolved orphaned comments must be excluded from the active sidebar `N orphaned` badge count. Empty/whitespace bodies, invalid severities, mismatched anchor kinds, unknown section keys, malformed/out-of-bounds line ranges (`0`, non-numeric, `start > end`, `end > line_count`), non-boolean `resolved` values, or comments on deleted/oversized/binary files must return `HTTP 400`. Unauthorized anchor paths or unknown comment `id` must return `HTTP 404`.

- **Ex 6.1:** New `Blocker` on `docs/requirements/auth.md` §2 starts `draft` (excluded); `Publish for Agent` transitions to `published` with `snapshot_sha` (included).
- **Ex 6.2:** Clicking line 42 on `lib/auth.rs` creates a `Question` anchored to `lines 42..42` with baseline hash + line snippet.
- **Ex 6.3:** Published comment on `lib/auth.rs:40-45` survives edit/deletion of lines 40–45 with badge `orphaned`.
- **Ex 6.4 (fail):** Empty/whitespace body, severity `Critical`, `start > end`, `end > line_count`, line anchor on `.md`, unknown heading key, or comment on binary/deleted file returns `HTTP 400`.
- **Ex 6.5 (fail):** `../outside.md`, `.git/config`, or unknown comment `id` returns `HTTP 404`.
- **Ex 6.6 (fail):** Editing or deleting a `published` comment (resolved or unresolved), resolving/reopening a `draft` comment, mutating while branch-frozen, or submitting an unknown/expired `snapshot_id` on create or publish returns `HTTP 409`; omitted, `null`, or non-boolean `resolved` on a resolution toggle, or supplying `resolved` on `create`/`edit`, returns `HTTP 400`.
- **Ex 6.7 (Resolve & Reopen):** Clicking `Resolve` on a `published` comment collapses it behind `Show Resolved (1)`, excludes it from the active sidebar `orphaned` count if orphaned, persists across reload, and syncs across open tabs (`R9.3`); repeating `Resolve` returns `HTTP 200` idempotently; clicking `Reopen` restores it to active inline view (and active `orphaned` count if orphaned).

### R7: Deterministic Export — UI & CLI (`lens review export`)

UI must provide `Export Review for Agent` (defaulting to unresolved `published` comments with an opt-in include-resolved option); CLI must provide `lens review export [PATH] [--json | --markdown] [--include-resolved]`. `export` as the first positional arg after `lens review` selects this subcommand (`./export` targets a literal path). `--json` and `--markdown` are mutually exclusive; default is `--markdown`; both flags exits non-zero on `stderr` with empty `stdout`. Exports must contain **only `published` comments** (never `draft`, under any flag combination) and must **exclude `resolved` comments by default** unless `--include-resolved` (or the UI/HTTP include-resolved option) is set. Order: severity (`Blocker` → `Question` → `Nit`), `path` (lexicographical), same-file anchor position (active `section` in persisted document order → active `lines` by `start_line`, `end_line` → active `file` → `orphaned` by original anchor key/line), `created_at`, then `id` (lexicographical). Offline CLI export must evaluate `orphaned` and `document order` from persisted state (re-reading the working-tree file only if present and readable, otherwise keeping persisted `orphaned` state without failing). JSON schema (`schema_version: 1`, additive `"resolved"` field):

```json
{"schema_version":1,"worktree":"<path>","branch":"<refs/heads/name|HEAD@detached>","comments":[{"id":"...","severity":"Blocker","state":"published","resolved":false,"path":"...","anchor":{"kind":"section","heading_path":["..."],"occurrence":0},"snippet":"...|null","snapshot_sha":"<sha>","body":"...","orphaned":false,"created_at":"<RFC3339>"}]}
```

(`anchor` uses `{"kind":"lines","start_line":N,"end_line":M}` or `{"kind":"file"}` for the other kinds; `snippet` is `string|null`.) Empty export exits `0` (`comments: []` or `No published review comments.`). Invalid/conflicting flags, missing/unreadable paths, non-worktree paths, or unreadable/corrupted state must exit non-zero on `stderr` with empty `stdout`.

- **Ex 7.1 (Draft exclusion & same-file order):** `docs/a.md` has 2 `draft`, 1 `published` `Nit` (§2), 1 `published` `Blocker` (active §1), 1 `published` `Blocker` (`orphaned` §old); `lib/auth.rs` has 1 `published` `Blocker` (active line 10), 1 `published` `Blocker` (active file-level). `--json` emits `[docs/a.md Blocker §1, docs/a.md Blocker orphaned §old, lib/auth.rs Blocker line 10, lib/auth.rs Blocker file, docs/a.md Nit §2]`.
- **Ex 7.2:** `lens review ./export` opens a literal path named `export` instead of running `export`.
- **Ex 7.3:** After `lens stop`, `lens review export` defaults to Markdown and exits `0`.
- **Ex 7.4:** Zero published comments exits `0` with `comments: []` (JSON) or `No published review comments.` (Markdown).
- **Ex 7.5 (fail):** `--json --markdown` or `--yaml` exits non-zero on `stderr`, empty `stdout`.
- **Ex 7.6 (fail):** `/tmp/plain`, `/no/such/path`, or corrupted state exits non-zero on `stderr`, empty `stdout`.
- **Ex 7.7 (Resolved exclusion & `--include-resolved`):** With 1 `draft`, 1 unresolved `published`, and 1 resolved `published` comment, default `lens review export` and UI export emit only the unresolved `published` comment; `--include-resolved` (and the UI toggle) emits both `published` comments with `"resolved": false` and `"resolved": true`, still excluding the `draft`.

### R8: Zero Repo Pollution & State Isolation

Lens must never create, modify, or delete any file inside the target worktree or `.git/`. All persistent review state must live in the user-local state directory outside the repo with owner-only permissions where supported, keyed by `(canonical worktree path, refs/heads/<branch>)` for named branches and `(canonical worktree path, "HEAD@detached")` for detached `HEAD`. Unwritable state dirs must exit non-zero on `stderr` and must **never** fall back to repo writes.

- **Ex 8.1:** After review, marks, publish, and export, `git status` and `.git/` show zero Lens writes.
- **Ex 8.2:** Publishing in `feat-a` worktree leaves `main` worktree export empty.
- **Ex 8.3:** Committing on detached `HEAD` stays inside `HEAD@detached` (no false branch-switch banner).
- **Ex 8.4 (fail):** Read-only state dir exits non-zero with zero repo writes.

### R9: Cross-Rule Races & Lifecycle

1. **Commit vs `Publish`/`Mark Reviewed`:** Both must bind strictly to the caller's displayed `snapshot_id` (never an unseen commit); published comments must retain immutable `snapshot_sha`/`snippet` and re-evaluate `orphaned` on apply.
2. **Branch switch mid-session:** Switching branches (or named ↔ detached `HEAD`) must keep old state untouched and show `Branch changed from <old> to <new> — reload to switch context`; reloading must open the new context under `R2` (retaining explicit CLI `--base` if supplied; if incompatible, it must show an inline error without corrupting either context).
3. **Multi-tab single-user behavior:** Persisted updates must sync across tabs without clobbering another tab's unsaved draft editor; concurrent `edit` on the same `draft` must resolve last-write-wins; concurrent `publish`+`publish` must be idempotent (`HTTP 200`, keeping first `snapshot_sha`/`snippet`); editing or deleting a draft already published in another tab must return `HTTP 409` with zero duplicates.
4. **`lens stop` mid-session:** `lens stop` must drain in-flight review requests within a bounded grace period, release listeners and watchers, persist all drafts/published comments/section hashes/order metadata, and restore them on the next `lens review`.

- **Ex 9.1 (Commit vs `Publish`):** Publishing §2 on `aaa1111` while agent commits `bbb2222` keeps comment `published` at `aaa1111`, alerts `bbb2222`, and re-evaluates `orphaned` on apply.
- **Ex 9.2 (Commit vs `Mark Reviewed`):** Marking §1 on displayed `aaa1111` while `bbb2222` waits hashes `aaa1111`, so `bbb2222`'s edit shows `Updated` after apply.
- **Ex 9.3 (Branch switch & incompatible `--base`):** `git switch feat-b` during `feat-a` review keeps `feat-a` untouched and shows the banner; reloading with retained `--base` that shares no common ancestor with `feat-b` shows an inline error without corrupting either context.
- **Ex 9.4 (Two tabs — LWW, idempotent publish & `409`):** Concurrent `edit`s on the same `draft` keep the last write; concurrent `publish`+`publish` returns `HTTP 200` keeping the original `snapshot_sha`/`snippet`; editing a draft already published in Tab B returns `HTTP 409` with zero duplicates; Tab A's unsaved §2 editor stays intact when Tab B marks §1 `Reviewed`.
- **Ex 9.5 (`lens stop` durability):** Stop and reopen restores exact drafts, published comments, and section states.

## 4. System Sequence Diagrams

### SSD-RW-1: Open, Mid-Review Commit & In-Place Apply

```mermaid
sequenceDiagram
    actor Reviewer
    participant Browser
    participant Lens
    actor Agent

    Reviewer->>Lens: lens review with optional path and base
    Lens-->>Reviewer: Print authenticated loopback URL
    Reviewer->>Browser: Open URL with session token
    Browser->>Lens: Request workbench and Docs-first changed-file list
    Lens-->>Browser: Return grouped files, snapshot ID, and section states
    Reviewer->>Browser: Open spec file and mark section 1 Reviewed
    Browser->>Lens: Persist section 1 hash with displayed snapshot ID
    Lens-->>Browser: Confirm section 1 Reviewed

    Agent->>Lens: Save or commit edit in worktree
    Lens-->>Browser: Push coalesced update notification
    Browser-->>Reviewer: Show sticky banner with Apply & Stay Here
    Reviewer->>Browser: Click Apply & Stay Here
    Browser->>Lens: Request latest snapshot
    Lens-->>Browser: Return updated view preserving scroll, anchor, and drafts
```

### SSD-RW-2: Draft Comment, Publish & Agent CLI Export

```mermaid
sequenceDiagram
    actor Reviewer
    participant Browser
    participant Lens
    actor Agent

    Reviewer->>Browser: Create Blocker comment on section 2 or source line 42
    Browser->>Lens: Save draft comment with displayed snapshot ID
    Lens-->>Browser: Confirm draft saved

    Agent->>Lens: lens review export --json
    Lens-->>Agent: Exit 0 with empty comments array

    Reviewer->>Browser: Click Publish for Agent
    Browser->>Lens: Transition draft to published with displayed snapshot ID
    Lens-->>Browser: Confirm published state

    Agent->>Lens: lens review export --json
    Lens-->>Agent: Exit 0 with deterministic JSON of published comments
```

## 5. External Operation Contracts

| ID | Operation | Preconditions | Postconditions | Failures |
|---|---|---|---|---|
| `OC-RW-1` | `open_review_workbench(path?, base?)` | Valid worktree (`R1`), resolvable `base` (`R2`), writable state dir (`R8`). | Isolated token session active; Docs-first list ready; other sessions unchanged. | Per `R1`, `R2`, `R8`. |
| `OC-RW-2` | `apply_worktree_update(token, path)` | Valid token (`R1`); authorized path (`R3`). | Returns latest native view or deleted-file notice (`R3`); updates section statuses (`R5`) and `orphaned` flags (`R6`). | Per `R1`, `R3`. |
| `OC-RW-3` | `mark_reviewed(token, path, scope, snapshot_id, reviewed?)` | Valid token (`R1`); authorized path (`R3`); valid `scope`/key, boolean `reviewed` (default `true`), and `snapshot_id` (`R5`). | When `reviewed` is `true` (default), persists normalized section hashes for the displayed snapshot; when `reviewed` is `false`, removes matching stored section hashes; syncs across tabs (`R9.3`) when stored state changes. | Per `R1`, `R3`, `R5`. |
| `OC-RW-4` | `mutate_review_comment(token, action, snapshot_id?, resolved?)` | Valid token (`R1`); valid anchor, body, severity, transition (`edit`/`delete`/`publish`/resolution toggle with required boolean `resolved`), and `snapshot_id` (`R6`). | Applies `draft`/`published`/`resolved` mutation (`R6`), persists outside repo (`R8`), syncs across tabs (`R9.3`). | Per `R1`, `R6`, `R9.3`. |
| `OC-RW-5` | `export_published_review(path?, format?, include_resolved?)` | Valid worktree, mutually exclusive format (`R7`), readable state (`R8`). | Offline deterministic export of strictly `published` comments (excluding `resolved` unless opted in) per `R7` schema; exits `0`. | Per `R7`. |
