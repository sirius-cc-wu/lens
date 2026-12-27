---
type: "Architecture"
title: "Live Spec and PR Review Workbench Architecture"
description: "Living technical architecture for lens review: isolated module layout, ports and adapters, additive IPC, AST section tracking, bounded snapshot cache, SSE live updates, owner-private JSON persistence, standalone HTTP router, and graceful SSE shutdown."
id: "ARCH-REVIEW-WORKBENCH"
status: "accepted"
verified: { by: "human:sirius", at: "2026-12-27" }
tags: [architecture, review-workbench, ipc, sse, persistence, security]
generated: { by: "agent/thinker", at: "2026-12-27T18:42:00+08:00" }
---

# Live Spec and PR Review Workbench Architecture

Provenance: [REQ-REVIEW-WORKBENCH](../requirements/review-workbench.md) · [VISION](../../VISION.md) · Accepted ADRs: [ADR-002](../decisions/adr-002-loopback-viewer-scope.md), [ADR-007](../decisions/adr-007-poll-known-document-paths.md), [ADR-017](../decisions/adr-017-session-plantuml-server.md), [ADR-022](../decisions/adr-022-per-user-background-service.md), [ADR-024](../decisions/adr-024-background-service-stop-command.md), [ADR-025](../decisions/adr-025-in-browser-source-code-rendering.md), [ADR-027](../decisions/adr-027-native-parser-math-pulldown-cmark-013.md), [ADR-028](../decisions/adr-028-unix-only-platform-scope.md), [ADR-029](../decisions/adr-029-review-workbench-boundaries.md).

## 1. Logical Topology & Module Layout

`lens review` reuses the per-user background service (`ADR-022`), session-fixed PlantUML renderer (`ADR-017`), Markdown parser (`ADR-027`), and bundled viewer assets (`katex.css`, `katex.js`, `mermaid.js`) while keeping review state, routes, and persistence isolated from `ViewerState`.

```mermaid
flowchart LR
    CLI["CLI (src/main.rs)"] -->|"lens review (IPC)"| IPC["service::{protocol,client,server}"]
    CLI -->|"lens review export (offline)"| EXP["review::export"]
    IPC -->|"ManagedSession::Review"| RS["ReviewSession (src/review/)"]
    RS --> HTTP["review::routes (axum Router + SSE)"]
    RS --> WATCH["review::watch (500ms poll + 250ms coalesce)"]
    RS --> SNAP["review::snapshot (bounded SnapshotCache)"]
    RS --> STORE["AtomicJsonReviewStore (ReviewStorePort)"]
    WATCH --> GIT["GitCliAdapter (GitPort)"]
    SNAP --> GIT
    SNAP --> CONT["review::containment"]
    SNAP --> SEC["review::sections (pulldown-cmark AST)"]
    HTTP --> SNAP
    HTTP --> STORE
    HTTP --> CONT
    HTTP --> PUML["viewer::rendering (ADR-017)"]
    EXP --> STORE
    EXP --> CONT
    EXP --> SEC
    HTTP --> UI["review.{js,css} + shared katex/mermaid"]
```

### Target Module Layout

| Path | Responsibility | GRASP Basis |
|---|---|---|
| `src/review/mod.rs` | Module declarations, re-exports, and `pub(crate)` ports (`GitPort`, `ReviewStorePort`, `ClockPort`). | Indirection |
| `src/review/session.rs` | `ReviewSession`, `ReviewLaunchRequest`, `SystemClock`, `start_review_session*`, and offline `export_review` wiring. | Controller |
| `src/review/types.rs` | Type-anchored values (`WorktreeRoot`, `BranchKey`, `SnapshotId`, `CommitSha`, `CommentId`, `CommentBody`, `SectionKey`, `LineRange`, `Anchor`, `CommentState`, `Severity`, `ReviewComment`, `ReviewRecord`, `FileStatus`) and `ReviewRecord` state-machine transitions. | Information Expert, High Cohesion |
| `src/review/sections.rs` | Pure Markdown AST section partitioning (`into_offset_iter()` with `LENS_OPTIONS`), SHA-256 hashing, UTF-8-safe snippet truncation, review HTML section wrapping, and review link resolution. | Information Expert |
| `src/review/anchors.rs` | Pure comment anchor/orphan evaluation, `section_orders` syncing, and synced snapshot helpers. | Information Expert, High Cohesion |
| `src/review/containment.rs` | `ContainedScope<'a>`, worktree containment, `tracked_paths` allowlist, single-open `2,097,152`-byte cap, binary/UTF-8 check, uniform `HTTP 404`. | Pure Fabrication, Protected Variations |
| `src/review/git.rs` | `GitCliAdapter` (`GitPort`) invoking `Command::new("git")` with `-C`, `--`, and `-z`. | Pure Fabrication, Protected Variations |
| `src/review/store.rs` | `AtomicJsonReviewStore` (`ReviewStorePort`) in owner-private local state dir with atomic temp-sync-rename writes. | Pure Fabrication, Protected Variations |
| `src/review/snapshot.rs` | `SnapshotCache` retaining `BranchKey`-bound `Arc<ReviewSnapshot>` entries (`HEAD`, changed files, separate bounded lazy `viewed_files` and `diagrams` maps). | Creator, Information Expert |
| `src/review/state.rs` | `ReviewAppState`, `ReviewAppStateInit`, compile-time `RecordGuard<'a>` lock witness, transactional mutations, and single-lock snapshot/diagram lookup. | Information Expert, Controller |
| `src/review/watch.rs` | Supervised polling loop (`POLL_INTERVAL = 500ms`, `COALESCE_WINDOW = 250ms`) emitting coalesced `ReviewEvent` messages over `broadcast`. | Pure Fabrication, Low Coupling |
| `src/review/routes.rs` | Standalone `axum::Router` for review routes, auth/security headers, sidebar projection, `mark_reviewed`, SSE `/review/events`, context reload, export handler, and embedded assets. | Controller |
| `src/review/views.rs` | HTTP view and diagram response rendering. | Low Coupling |
| `src/review/page.rs` | HTML workbench shell and text/source view rendering. | Information Expert |
| `src/review/comments.rs` | Thin HTTP comment CRUD and publish handlers delegating state transitions to `ReviewRecord`. | Controller |
| `src/review/export.rs` | Pure deterministic sorting and JSON (`schema_version: 1`) / Markdown rendering shared by HTTP and offline CLI export. | Information Expert, High Cohesion |
| `src/viewer/assets/{viewer-media.js,document-content.css}` | Shared root-scoped PlantUML/KaTeX/Mermaid enhancement and document-content stylesheet shared by `lens` viewer and review shells. | Protected Variations, High Cohesion |
| `src/viewer/assets/{review.js,review-ui.js,review-preservation.js,review-sse.js,review-comments.js,review.css}` | Modular review UI: pure UI/DOM builders, Docs-first sidebar, sticky update banner, `Apply & Stay Here` preservation, SSE reconnect, anchored comment CRUD/export, `.puml` source toggle. | Low Coupling |

### Minimal Integration Hooks in Existing Modules

- `src/main.rs` / `src/lib.rs`: Add `Review` and nested `Export` subcommands (preserving `lens [TARGET]`, `--scope`, `stop`, `./review`, `./export`); expose `#[doc(hidden)] pub async fn review` and `review_export`.
- `src/service/{protocol,client,server}.rs`: Add `ServiceRequest::Review(ReviewRequest)` and `ManagedSession::{Document(ViewerSession), Review(ReviewSession)}`; update `ServiceController::stop` to drain retained sessions **concurrently** within `SHUTDOWN_DRAIN_TIMEOUT = 1000ms` **before** replying `ServiceResponse::Stopped`.
- `src/viewer/capability.rs`: Promote `inject_capability` to `pub(crate)` and add `/review/diagrams/` (`<img src>`) and `/review/view/` (`<a href>`) prefixes.
- `src/markdown.rs`: Promote `LENS_OPTIONS` to `pub(crate)` and expose a generic, review-agnostic `render_markdown_with_hooks` callback seam (zero review URLs or markup).
- Visibility promotions only: `source_link::{read_bounded_bytes_from_file, BoundedRead}`, `viewer::generate_session_token`, `viewer::page::{content_security_policy, document_content_stylesheet, katex_script, katex_stylesheet, mermaid_script, viewer_media_script}`, `viewer::rendering::{renderer_client, request_diagram}` → `pub(crate)`.

### Ports & `Cargo.toml` Delta

| Port (`src/review/mod.rs`) | Adapter | Purpose |
|---|---|---|
| `GitPort` | `GitCliAdapter` | Deterministic testing of ref resolution, modes, renames, dangling `origin/HEAD`, and races without subprocesses. |
| `ReviewStorePort` | `AtomicJsonReviewStore` | Decouples persistence/export from OS state dirs, permissions, and rename semantics. |
| `ClockPort` | `SystemClock` | Deterministic RFC 3339 UTC formatting (`YYYY-MM-DDTHH:MM:SSZ`) from `std::time::SystemTime`. |

- `tokio = "=1.35.1"`: add `"process"` and `"sync"` features.
- Add one pure-Rust SHA-256 crate (e.g., `sha2`).
- Do **not** add `git2`/`gix`, `rusqlite`/`redb`, `notify`, or `chrono`/`time`.

## 2. Architectural Rules (`A1`–`A9`)

### A1: Module Isolation & Pure Production API

`src/review/` must remain isolated from `ViewerState` and colocate `GitPort`, `ReviewStorePort`, and `ClockPort` in `src/review/mod.rs`. `review::{types, sections, containment, export}` must perform zero network, IPC, or background-task side effects. All new code in `src/review/` and new integration hooks must contain zero `#[cfg(test)]` test hooks or test-mode branches (existing `src/service/server.rs` `ControllerStats` is pre-existing legacy outside this scope); default constructors must delegate through the port seams. `ViewerSession` behavior must remain unchanged. Realizes `R1`, `R8`.

### A2: CLI Grammar & Additive `ProtocolVersion(1)` IPC

`src/main.rs` must route `lens review` and `lens review export` while keeping `lens [TARGET]`, `--scope`, `stop`, `lens ./review`, and `lens review ./export` as literal paths. `ReviewRequest` (within `ProtocolVersion(1)` and `MAX_FRAME_BYTES = 65_536`) must carry `protocol_version`, `request_id`, `invocation_directory: WirePath`, `path: Option<WirePath>`, `base: Option<String>`, `plantuml_server: Option<String>`, `state_dir_override: Option<WirePath>` (invoking shell's `LENS_STATE_DIR`), and `xdg_state_home: Option<WirePath>` (invoking shell's `XDG_STATE_HOME`), preventing split-brain persistence when sharing a daemon. Because an older daemon cannot decode `ServiceRequest::Review` and drops the connection after logging `MalformedJson`, the client must map unexpected EOF or decode failure on a `Review` exchange to an error directing the user to run `lens stop` and retry. `lens review export` must run offline with zero IPC and zero daemon startup. Realizes `R1`, `R7`, `R8`.

### A3: `GitCliAdapter` & Worktree Containment

`GitCliAdapter` must run `Command::new("git")` with explicit args (`-C <worktree>`, `--`, `-z`), never via a shell. It must:

- Resolve worktree root via `rev-parse --show-toplevel`, common Git dir via `rev-parse --git-common-dir`, reject bare repos (`--is-bare-repository`) and unborn `HEAD` (`rev-parse --verify HEAD`).
- Resolve `base` strictly: (1) `--base <REF>` (fail loudly, no fallthrough), (2) symbolic `refs/remotes/origin/HEAD` if resolvable to a commit (fall through if dangling), (3) qualified refs `refs/remotes/origin/main` → `refs/heads/main` → `refs/remotes/origin/master` → `refs/heads/master`. Fail if `merge-base(base, HEAD)` is absent.
- Diff `merge-base..working-tree` via `git diff -z --raw -M <merge_base>` (exposing `old_mode`/`new_mode`), excluding entries whose active/deleted mode is `120000` (symlink) or `160000` (submodule) across `A`/`M`/`D`/`R`/`T` (mapping regular-file `T`/`U` to `Modified`). List untracked candidates via `git ls-files -z --others --exclude-standard` and **filter them through containment checks before admitting them to the sidebar** (excluding untracked hidden paths and symlinks). Collect `tracked_paths` via `git ls-files -z -s` excluding `120000`/`160000`.

`review::containment` must reject `..`, empty/NUL/drive-prefix segments, and `.git` segments (case-insensitive), requiring either membership in `tracked_paths` (allowing tracked dotfiles and tracked `.gitignore` matches) or a visible non-ignored untracked regular file with **no hidden component in any segment**. It must open authorized files once without following symlinks (POSIX `O_NOFOLLOW` + `fstat` regular-file check), reading via `read_bounded_bytes_from_file(file, 2_097_152)` **before** NUL/UTF-8 checks. Rejections, symlinks, dirs, FIFO/socket/devices, missing non-deleted paths, and unreadable files collapse to uniform `HTTP 404` with zero leakage. Realizes `R1`, `R2`, `R3`.

### A4: Type-Anchored Domain Invariants

`review::types` must validate invariants at construction:

- `WorktreeRoot(PathBuf)`: canonical absolute directory.
- `BranchKey`: `Named(String)` storing full `refs/heads/<branch>` or `Detached` serialized as `"HEAD@detached"` (no collision with a branch named `HEAD@detached`).
- `SnapshotId(u64)`: monotonic per session. `CommitSha(String)`: 40/64 lowercase hex chars. `CommentId(String)`: CSPRNG hex via `getrandom`. `CommentBody(String)`: trimmed non-empty UTF-8. `Severity`: `Blocker | Question | Nit`.
- `SectionKey { heading_path: Vec<String>, occurrence: usize }`: preamble is `{ heading_path: [], occurrence: 0 }`; canonical persisted `section_key_id` is compact JSON of `[heading_path, occurrence]` (`serde_json::to_string(&(&key.heading_path, key.occurrence))`), preventing delimiter collisions.
- `LineRange { start_line: NonZeroUsize, end_line: NonZeroUsize }`: `start_line <= end_line`, checked against `1..=line_count` (`0`-byte file has `line_count = 0`, rejecting all ranges with `HTTP 400`).
- `Anchor`: `Section { path, heading_path, occurrence }` (Markdown only) | `Lines { path, start_line, end_line }` (non-Markdown UTF-8 text only, including `.puml` via source-line toggle) | `File { path }` (non-Markdown regular files only).
- `CommentState`: `Draft` (`"draft"`) | `Published { snapshot_sha: CommitSha }` (`"published"`). Repeated `publish` on `Published` returns `HTTP 200` preserving original `snapshot_sha`/`snippet`; `edit`/`delete` on `Published` returns `HTTP 409`.
- `MAX_SNIPPET_CHARS = 240`: `section` snippets truncate on a UTF-8 char boundary; `lines` snippets preserve normalized `start_line..=end_line` text (bounded by the 2 MB file cap); `file` stores `anchor_hash: null`, `snippet: null`. Realizes `R5`, `R6`, `R7`, `R8`.

### A5: AST Section Partitioning & Bounded `SnapshotCache`

`review::sections` must partition Markdown with `Parser::new_ext(body, LENS_OPTIONS).into_offset_iter()` (never regex) so `#` inside code blocks never splits sections. Frontmatter + text before the first heading forms the preamble (`[], 0`). `section_hash` is lowercase hex SHA-256 of `CRLF -> LF` normalized heading line + body with trailing spaces/tabs trimmed per line (`trim_end_matches([' ', '\t'])`). `lines` `anchor_hash` is SHA-256 of `CRLF -> LF` normalized `start_line..=end_line` (untrimmed). Line counts split on `\n` after `CRLF -> LF`, excluding a trailing final newline.

`SnapshotCache` must bind each `ReviewSnapshot` to its `BranchKey`, retain at most `MAX_RETAINED_SNAPSHOTS = 16` snapshots and `MAX_SNAPSHOT_BYTES = 32 * 1024 * 1024`, evicting oldest-first while **never** evicting the active head. Each snapshot holds changed files plus a bounded lazy `viewed_files` map for unchanged linked repo files opened via `/review/view/*path?snapshot_id=N` (accounted in `MAX_SNAPSHOT_BYTES`; evicting oldest non-changed entries if full), so diagrams and snapshot-pinned mutations resolve strictly against the displayed snapshot. Mutations and diagram fetches validate both `snapshot_id` presence and matching `BranchKey`, returning `HTTP 409` if unknown, evicted, or mismatched. Realizes `R3`, `R4`, `R5`, `R6`, `R9.1`.

### A6: Supervised Watcher, Broadcast & Branch-Switch Freeze

`review::watch` must poll on `POLL_INTERVAL = 500ms` (`ADR-007`) using a lightweight fingerprint (`BranchKey`, `HEAD` SHA, changed-file list/statuses, `(size, mtime)`). On change, wait `COALESCE_WINDOW = 250ms` (capped at `MAX_COALESCE_DELAY = 1000ms`), build a new `ReviewSnapshot` in `spawn_blocking`, insert into `SnapshotCache`, recompute `orphaned` and `section_orders`, **persist updates to `ReviewStorePort` whenever `orphaned` flags or changed-file `section_orders` changed** (if not frozen), and broadcast a `ReviewEvent` (`tokio::sync::broadcast`, capacity `64`).

`GET /review/events` emits SSE with `15s` keepalives: `worktree_updated` (`snapshot_id`, `head_sha`, `short_head`, `changed_file_count`, `updated_section_count`), `branch_changed` (`old_branch`, `new_branch`), `state_synced`, and `resync` (on `RecvError::Lagged`). When `new_branch != session.branch`, the session must enter `branch_frozen`, freeze writes against the old `BranchKey` (`HTTP 409 { "error": "branch_changed" }`), and emit `branch_changed`. `POST /review/context/reload` checks live `GitPort` directly, re-evaluates `R2` (retaining explicit CLI `--base`), and either clears `SnapshotCache`, swaps `session.branch`, loads the new context, and emits `state_synced`, or returns `HTTP 409 { "error": "base_incompatible", "message": "..." }` leaving both contexts untouched. Realizes `R4`, `R7`, `R9.2`, `R9.3`.

### A7: `AtomicJsonReviewStore` & Zero Repo Pollution

Resolve state dir from the invoking request's `state_dir_override` (`LENS_STATE_DIR`) → `xdg_state_home` (`$XDG_STATE_HOME/lens/review`) → `$HOME/.local/state/lens/review`. **Reject** any resolved directory whose canonical path (or nearest existing ancestor) equals or lies inside `WorktreeRoot` or `git-common-dir` (covers linked worktrees). Enforce POSIX owner-only permissions (`0700` dir, `0600` file) and fail non-zero if unwritable/unsecurable with **zero** fallback to repo or `.git/` writes.

Key: `<state_dir>/<sha256(canonical_worktree + "\0" + branch_key)>.json`. Writes hold a per-key `Arc<tokio::sync::Mutex<()>>`, write UTF-8 JSON to a sibling temp file, `sync_all()`, and atomically rename (syncing parent dir on Unix). Persisted schema (`schema_version: 1`):

```json
{
  "schema_version": 1,
  "worktree": "<canonical path>",
  "branch": "<refs/heads/name|HEAD@detached>",
  "sections": { "<path>": { "[\"<heading>\",0]": "<sha256>" } },
  "section_orders": { "<path>": [{ "heading_path": [], "occurrence": 0 }] },
  "comments": [{
    "id": "<hex>", "created_at": "<RFC3339Z>", "severity": "Blocker",
    "state": "draft", "body": "<trimmed>",
    "anchor": { "kind": "section", "path": "<path>", "heading_path": [], "occurrence": 0 },
    "anchor_hash": "<sha256|null>", "snippet": "<str|null>",
    "snapshot_sha": "<sha|null>", "orphaned": false
  }]
}
```

(`anchor` uses `{"kind":"lines","path":"...","start_line":N,"end_line":M}` or `{"kind":"file","path":"..."}`; `published` comments always have non-null `snapshot_sha`.) Corrupted JSON, unknown `schema_version`, or unreadable files fail loudly without truncating. Per-key mutex yields sequential LWW on concurrent `draft` `edit`, idempotent `HTTP 200` on concurrent `publish` (keeping first `snapshot_sha`/`snippet`), and `HTTP 409` when editing/deleting a comment published by another tab. Realizes `R7`, `R8`, `R9.3`.

### A8: Standalone Router, Auth, Wire Schemas & Client Preservation

`review::routes::router` is isolated from `viewer::routes::router`, guarded by constant-time token middleware accepting `?token=` (for `EventSource`, navigation, and `<img>`) or `X-Lens-Token:` (`HTTP 401` before inspecting files/state). All responses set `Referrer-Policy: no-referrer` and `content_security_policy()`; API/SSE add `Cache-Control: no-store`. Rendered HTML passes through `viewer::capability::inject_capability` so `/review/diagrams/` `<img>` and `/review/view/` `<a>` carry `?token=`.

| Route | Request / Response Contract |
|---|---|
| `GET /` | Workbench HTML (`review.{js,css}`, shared `katex`/`mermaid`). |
| `GET /review/files` | Returns `base`, `branch`, `head_sha`, `snapshot_id`, `branch_frozen`, `specs_and_docs[]`, `code_and_tests[]`, section states, `orphaned` counts. |
| `GET /review/view/*path` | Native view for `?snapshot_id=` (default head): rendered Markdown (relative links → `/review/view/*`), standalone `.puml` (with source-line toggle), line-numbered source, or `HTTP 200` deleted/oversized/binary notice. |
| `GET /review/diagrams/:snapshot_id/:diagram_key` | PlantUML SVG proxy (`ADR-017`); `HTTP 409` if evicted/branch-mismatched. |
| `GET /review/events` | SSE stream (`worktree_updated`, `branch_changed`, `state_synced`, `resync`). |
| `POST /review/context/reload` | Live `GitPort` branch-switch reload (`HTTP 200` new context or `HTTP 409` `base_incompatible`). |
| `POST /review/sections/reviewed` | `{ path, scope: { kind: "section", heading_path, occurrence } or { kind: "file" }, snapshot_id, reviewed?: bool (default true) }` → `{ path, snapshot_id, sections[], section_counts }`. |
| `GET/POST /review/comments` | List all comments; create draft `{ anchor, severity, body, snapshot_id }` → `HTTP 201 ReviewComment`. |
| `PATCH/DELETE /review/comments/:id` | Edit `{ body?, severity? }` or delete `draft` only (`HTTP 409` if `published`; `HTTP 404` if unknown). |
| `POST /review/comments/:id/publish` | `{ snapshot_id }` → `HTTP 200 ReviewComment` (idempotent). |
| `POST /review/comments/publish-all` | `{ snapshot_id }` → `HTTP 200 { published[] }`. |
| `GET /review/export` | `?format=json` or `markdown` (default `markdown`); `published` only. |
| `GET /review.{js,css}`, `/review-{ui,preservation,sse,comments}.js`, `/viewer-media.js`, `/document-content.css`, `/katex.{css,js}`, `/mermaid.js` | Embedded assets (zero external CDNs). |

For `POST /review/sections/reviewed`, `reviewed: false` removes the targeted section key(s) from `ReviewRecord.sections` (for `scope.kind == "file"`, clearing all stored keys for that file; pruning empty per-file maps while retaining `section_orders`). Both `reviewed: true` and `reviewed: false` validate `path`, `snapshot_id`, `branch_frozen`, Markdown text eligibility, and `scope` identically; storage writes and `state_synced` broadcasts run only when stored state actually changed (returning idempotent `HTTP 200` when already `Unreviewed`, or rolling back cleanly on save failure).

In `review.js`, section and file controls render labels, `aria-pressed`, and disabled states per `R5` (sending `reviewed: false` when toggling off a `Reviewed` section or all-`Reviewed` file, and `reviewed: true` otherwise), and re-synchronize across all client transitions: initial render, toggle click response, `Apply & Stay Here` (`R4`), client-side file navigation (`navigateToUrl` / `popstate`, `R3`), and SSE `state_synced`, `branch_changed`, and `resync` / reconnect (`R9.2`, `A6`).

`review.js` `Apply & Stay Here` replaces document HTML in place while restoring scroll offset, active heading/`#L` anchor (nearest surviving parent or top if deleted), open `<details>`, and unsaved draft inputs; SSE reconnect uses `500ms` → `10s` exponential backoff without reload loops. Realizes `R1`, `R3`–`R7`, `R9.2`, `R9.3`.

### A9: Graceful Shutdown & Concurrent Session Drain

`ReviewSession` owns `shutdown_watch: tokio::sync::watch::Sender<bool>` plus `shutdown_sender: oneshot::Sender<()>`. `ReviewSession::stop()` must: (1) set `shutdown_watch` to `true` so open `/review/events` SSE streams close immediately, (2) signal `oneshot` to stop accepting new connections, (3) abort `watcher_task`, and (4) await `server_task` within `SHUTDOWN_DRAIN_TIMEOUT = 1000ms` (flushing any changed `orphaned`/`section_orders` and completing in-flight mutex-guarded atomic writes). `ServiceController::stop` must drain all retained `ManagedSession` handles **concurrently** (`join_all`) within `SHUTDOWN_DRAIN_TIMEOUT` (fitting inside `client.rs`'s `STOP_TIMEOUT = 3s`) and send `ServiceResponse::Stopped` **only after** draining finishes. Realizes `R9.4`, `ADR-024`.

## 3. Core Interaction Sequence

```mermaid
sequenceDiagram
    participant CLI as lens CLI
    participant Svc as ServiceController
    participant RS as ReviewSession
    participant Watch as review::watch
    participant Store as AtomicJsonReviewStore
    participant Browser as Browser Tab

    CLI->>Svc: ServiceRequest::Review with state_dir env
    Svc->>RS: start_review_session
    RS->>Store: Reject inside-repo dir, enforce owner ACL, load
    RS-->>Svc: ManagedSession::Review with loopback URL
    Svc-->>CLI: ServiceResponse::Ready
    Browser->>RS: GET / and GET /review/events with token
    RS-->>Browser: Workbench HTML and open SSE stream

    Watch->>Watch: Poll 500ms and coalesce 250ms
    Watch->>Store: Persist changed orphaned or section_orders
    Watch-->>Browser: SSE worktree_updated with new snapshot_id
    Browser->>RS: POST /review/comments with old snapshot_id
    RS->>Store: Lock key, temp write, sync_all, atomic rename
    Store-->>RS: Committed draft
    RS-->>Browser: HTTP 201 and broadcast state_synced

    CLI->>Svc: ServiceRequest::Stop
    Svc->>RS: Drain all sessions concurrently
    RS->>Browser: Signal shutdown_watch to close SSE stream
    RS->>Store: Finish in-flight atomic write within 1000ms
    RS-->>Svc: Session drained
    Svc-->>CLI: ServiceResponse::Stopped
```

## 4. Failure Modes & Security Boundaries

| Condition | Required Behavior |
|---|---|
| Missing/invalid token (route, `<img>`, SSE) | `HTTP 401` before inspecting files, cache, or store. |
| Traversal, `.git` (any case), symlink, dir, FIFO/socket/device, untracked hidden component, untracked ignored file, missing non-deleted path, unreadable file | Uniform `HTTP 404` with zero leakage; `O_NOFOLLOW` single-open. |
| Authorized regular file `> 2,097,152` bytes | `HTTP 200` oversized notice without reading past 2 MB (before NUL/UTF-8 check). |
| Authorized regular file `<= 2 MB`, NUL/invalid UTF-8 | `HTTP 200` binary notice (`file` comments stay active; `lines`/`section` orphan). |
| Deleted changed file | Sidebar status `deleted`; `/review/view/*` returns `HTTP 200` deleted notice; comments orphan. |
| Unknown/evicted/cross-branch `snapshot_id` | `HTTP 409` without mutating state or substituting head. |
| Invalid `scope`/anchor pairing, non-boolean `reviewed`, empty body, invalid severity, `start > end`, `end > line_count`, unknown section key | `HTTP 400`. |
| `edit`/`delete` on `published`, or write while `branch_frozen` | `HTTP 409` (no mutation, zero duplicates). |
| Repeated `publish` on `published` | `HTTP 200` preserving original `snapshot_sha` and `snippet`. |
| Older daemon rejecting `ServiceRequest::Review` | Client maps unexpected EOF/decode failure to `lens stop` hint. |
| State dir inside worktree/`git-common-dir`, unwritable, or corrupt JSON | Non-zero exit on `stderr` (empty `stdout` on `export`); zero repo/`.git/` writes. |
| Branch switch & incompatible `--base` reload | Freeze old context; emit `branch_changed`; reload returns `HTTP 409 base_incompatible` with zero corruption. |
| Offline `lens review export` missing/disallowed file | Emit `orphaned: true` without mutating JSON; on read error, retain persisted `orphaned` and exit `0`. |
| Open SSE stream during `lens stop` | `shutdown_watch` closes SSE; concurrent drain finishes within `1000ms` before `Stopped` reply. |
