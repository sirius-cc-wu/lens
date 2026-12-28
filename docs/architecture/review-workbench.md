---
type: "Architecture"
title: "Live Spec and PR Review Workbench Architecture"
description: "Living technical architecture for lens review: isolated module layout, ports and adapters, additive IPC, AST section tracking, pure base-comparison diffs, bounded snapshot cache, SSE live updates, owner-private JSON persistence, comment resolution, responsive mobile shell, SVG zoom lightbox, standalone HTTP router, and graceful SSE shutdown."
id: "ARCH-REVIEW-WORKBENCH"
status: "accepted"
verified: { by: "human:sirius", at: "2026-12-28" }
tags: [architecture, review-workbench, ipc, sse, persistence, security, diff, mobile, lightbox]
generated: { by: "agent/thinker", at: "2026-12-28T01:10:00+08:00" }
---

# Live Spec and PR Review Workbench Architecture

Provenance: [REQ-REVIEW-WORKBENCH](../requirements/review-workbench.md) · [REQ-REVIEW-CHANGE-DIFF](../requirements/review-workbench/change-diff.md) · [REQ-REVIEW-MOBILE-VIEWING](../requirements/review-workbench/mobile-viewing.md) · [VISION](../../VISION.md) · Accepted ADRs: [ADR-002](../decisions/adr-002-loopback-viewer-scope.md), [ADR-007](../decisions/adr-007-poll-known-document-paths.md), [ADR-017](../decisions/adr-017-session-plantuml-server.md), [ADR-022](../decisions/adr-022-per-user-background-service.md), [ADR-024](../decisions/adr-024-background-service-stop-command.md), [ADR-025](../decisions/adr-025-in-browser-source-code-rendering.md), [ADR-027](../decisions/adr-027-native-parser-math-pulldown-cmark-013.md), [ADR-028](../decisions/adr-028-unix-only-platform-scope.md), [ADR-029](../decisions/adr-029-review-workbench-boundaries.md).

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
    HTTP --> DIFF["review::diff (pure base comparison & unified hunks)"]
    DIFF --> SEC
    HTTP --> GIT
    HTTP --> STORE
    HTTP --> CONT
    HTTP --> PUML["viewer::rendering (ADR-017)"]
    EXP --> STORE
    EXP --> CONT
    EXP --> SEC
    HTTP --> UI["review-{ui,preservation,sse,comments,export-modal,diff,lightbox}.js + review.css"]
```

### Target Module Layout

| Path | Responsibility | GRASP Basis |
|---|---|---|
| `src/review/mod.rs` | Module declarations, re-exports, and `pub(crate)` ports (`GitPort`, `ReviewStorePort`, `ClockPort`). | Indirection |
| `src/review/session.rs` | `ReviewSession`, `ReviewLaunchRequest`, `SystemClock`, `start_review_session*`, and offline `export_review` wiring. | Controller |
| `src/review/types.rs` | Type-anchored values (`WorktreeRoot`, `BranchKey`, `SnapshotId`, `CommitSha`, `CommentId`, `CommentBody`, `SectionKey`, `LineRange`, `Anchor`, `CommentState`, `Severity`, `ReviewComment`, `ReviewRecord`, `FileStatus`) and `ReviewRecord` state-machine transitions. | Information Expert, High Cohesion |
| `src/review/sections.rs` | Pure Markdown AST section partitioning (`into_offset_iter()` with `LENS_OPTIONS`), full-document `byte_range: Range<usize>` recording on `MarkdownSection`, SHA-256 hashing, UTF-8-safe snippet truncation, review HTML section wrapping, and review link resolution. | Information Expert |
| `src/review/diff.rs` | Pure Markdown section base-change comparison, removed-section extraction, and bounded pure-Rust Myers/LCS single-column unified-hunk builder (`3` context lines) with zero subprocesses or third-party diff crates. | Information Expert, High Cohesion |
| `src/review/anchors.rs` | Pure comment anchor/orphan evaluation, `section_orders` syncing, and synced snapshot helpers. | Information Expert, High Cohesion |
| `src/review/containment.rs` | `ContainedScope<'a>`, worktree containment, `tracked_paths` allowlist, single-open `2,097,152`-byte cap, binary/UTF-8 check, uniform `HTTP 404`. | Pure Fabrication, Protected Variations |
| `src/review/git.rs` | `GitCliAdapter` (`GitPort`) invoking `Command::new("git")` with `-C`, `--`, and `-z`. | Pure Fabrication, Protected Variations |
| `src/review/store.rs` | `AtomicJsonReviewStore` (`ReviewStorePort`) in owner-private local state dir with atomic temp-sync-rename writes. | Pure Fabrication, Protected Variations |
| `src/review/snapshot.rs` | `SnapshotCache` retaining `BranchKey`- and `merge_base`-bound `Arc<ReviewSnapshot>` entries (`HEAD`, changed files, separate bounded lazy `viewed_files`, `base_comparisons`, and `diagrams` maps). | Creator, Information Expert |
| `src/review/state.rs` | `ReviewAppState`, `ReviewAppStateInit`, compile-time `RecordGuard<'a>` lock witness, transactional mutations, and single-lock snapshot/diagram lookup. | Information Expert, Controller |
| `src/review/watch.rs` | Supervised polling loop (`POLL_INTERVAL = 500ms`, `COALESCE_WINDOW = 250ms`) emitting coalesced `ReviewEvent` messages over `broadcast`. | Pure Fabrication, Low Coupling |
| `src/review/routes.rs` | Standalone `axum::Router` for review routes, auth/security headers, sidebar projection, `mark_reviewed`, SSE `/review/events`, context reload, export handler, and embedded assets. | Controller |
| `src/review/views.rs` | HTTP view and diagram response rendering. | Low Coupling |
| `src/review/page.rs` | HTML workbench shell and text/source view rendering. | Information Expert |
| `src/review/comments.rs` | Thin HTTP comment CRUD, publish, and `/resolve` handlers delegating state transitions to `ReviewRecord`. | Controller |
| `src/review/export.rs` | Pure deterministic sorting and JSON (`schema_version: 1`) / Markdown rendering shared by HTTP and offline CLI export. | Information Expert, High Cohesion |
| `src/viewer/assets/{viewer-media.js,document-content.css}` | Shared root-scoped PlantUML/KaTeX/Mermaid enhancement and document-content stylesheet shared by `lens` viewer and review shells. | Protected Variations, High Cohesion |
| `src/viewer/assets/{review.js,review-ui.js,review-preservation.js,review-sse.js,review-comments.js,review-export-modal.js,review-diff.js,review-lightbox.js,review.css}` | Modular review UI: pure UI/DOM builders, Docs-first sidebar, sticky update banner and file header, responsive mobile drawer, `Apply & Stay Here` preservation, SSE reconnect, anchored comment CRUD/resolve, isolated export modal, single-column diff rendering/filtering, `.puml` source toggle, and isolated SVG zoom lightbox. | Low Coupling |

### Minimal Integration Hooks in Existing Modules

- `src/main.rs` / `src/lib.rs`: Add `Review` and nested `Export` subcommands (preserving `lens [TARGET]`, `--scope`, `stop`, `./review`, `./export`) with `--include-resolved` on `lens review export` (default `false`); expose `#[doc(hidden)] pub async fn review` and `review_export`.
- `src/service/{protocol,client,server}.rs`: Add `ServiceRequest::Review(ReviewRequest)` and `ManagedSession::{Document(ViewerSession), Review(ReviewSession)}`; update `ServiceController::stop` to drain retained sessions **concurrently** within `SHUTDOWN_DRAIN_TIMEOUT = 1000ms` **before** replying `ServiceResponse::Stopped`.
- `src/viewer/capability.rs`: Promote `inject_capability` to `pub(crate)` and add `/review/diagrams/` (`<img src>`) and `/review/view/` (`<a href>`) prefixes.
- `src/markdown.rs`: Promote `LENS_OPTIONS` to `pub(crate)` and expose a generic, review-agnostic `render_markdown_with_hooks` callback seam (zero review URLs or markup).
- `src/viewer/assets/viewer-media.js`: Mark loaded PlantUML `<img>` and rendered Mermaid `<svg>` elements with passive `data-diagram-ready="1"` (cleared on error/retry); keep zero lightbox logic inside shared viewer assets.
- Visibility promotions only: `source_link::{read_bounded_bytes_from_file, BoundedRead}`, `viewer::generate_session_token`, `viewer::page::{content_security_policy, document_content_stylesheet, katex_script, katex_stylesheet, mermaid_script, viewer_media_script}`, `viewer::rendering::{renderer_client, request_diagram}` → `pub(crate)`.

### Ports & `Cargo.toml` Delta

| Port (`src/review/mod.rs`) | Adapter | Purpose |
|---|---|---|
| `GitPort` | `GitCliAdapter` | Deterministic testing of ref resolution, modes, renames, dangling `origin/HEAD`, and races without subprocesses. |
| `ReviewStorePort` | `AtomicJsonReviewStore` | Decouples persistence/export from OS state dirs, permissions, and rename semantics. |
| `ClockPort` | `SystemClock` | Deterministic RFC 3339 UTC formatting (`YYYY-MM-DDTHH:MM:SSZ`) from `std::time::SystemTime`. |

- `tokio = "=1.35.1"`: add `"process"` and `"sync"` features.
- Add one pure-Rust SHA-256 crate (e.g., `sha2`).
- Do **not** add `git2`/`gix`, `rusqlite`/`redb`, `notify`, `chrono`/`time`, or third-party diff crates (`similar`/`imara-diff`); `src/review/diff.rs` owns a bounded pure-Rust Myers/LCS unified-hunk builder.

## 2. Architectural Rules (`A1`–`A11`)

### A1: Module Isolation & Pure Production API

`src/review/` must remain isolated from `ViewerState` and colocate `GitPort`, `ReviewStorePort`, and `ClockPort` in `src/review/mod.rs`. `review::{types, sections, diff, containment, export}` must perform zero network, IPC, or background-task side effects. All new code in `src/review/` and new integration hooks must contain zero `#[cfg(test)]` test hooks or test-mode branches (existing `src/service/server.rs` `ControllerStats` is pre-existing legacy outside this scope); default constructors must delegate through the port seams. `ViewerSession` behavior must remain unchanged. Realizes `R1`, `R8`.

### A2: CLI Grammar & Additive `ProtocolVersion(1)` IPC

`src/main.rs` must route `lens review` and `lens review export [PATH] [--json | --markdown] [--include-resolved]` while keeping `lens [TARGET]`, `--scope`, `stop`, `lens ./review`, and `lens review ./export` as literal paths. `ReviewRequest` (within `ProtocolVersion(1)` and `MAX_FRAME_BYTES = 65_536`) must carry `protocol_version`, `request_id`, `invocation_directory: WirePath`, `path: Option<WirePath>`, `base: Option<String>`, `plantuml_server: Option<String>`, `state_dir_override: Option<WirePath>` (invoking shell's `LENS_STATE_DIR`), and `xdg_state_home: Option<WirePath>` (invoking shell's `XDG_STATE_HOME`), preventing split-brain persistence when sharing a daemon. Because an older daemon cannot decode `ServiceRequest::Review` and drops the connection after logging `MalformedJson`, the client must map unexpected EOF or decode failure on a `Review` exchange to an error directing the user to run `lens stop` and retry. `lens review export` must run offline with zero IPC and zero daemon startup. Realizes `R1`, `R7`, `R8`.

### A3: `GitCliAdapter` & Worktree Containment

`GitCliAdapter` must run `Command::new("git")` with explicit args (`-C <worktree>`, `--`, `-z`), never via a shell. It must:

- Resolve worktree root via `rev-parse --show-toplevel`, common Git dir via `rev-parse --git-common-dir`, reject bare repos (`--is-bare-repository`) and unborn `HEAD` (`rev-parse --verify HEAD`).
- Resolve `base` strictly: (1) `--base <REF>` (fail loudly, no fallthrough), (2) symbolic `refs/remotes/origin/HEAD` if resolvable to a commit (fall through if dangling), (3) qualified refs `refs/remotes/origin/main` → `refs/heads/main` → `refs/remotes/origin/master` → `refs/heads/master`. Fail if `merge-base(base, HEAD)` is absent.
- Diff `merge-base..working-tree` via `git diff -z --raw -M <merge_base>` (exposing `old_mode`/`new_mode`), excluding entries whose active/deleted mode is `120000` (symlink) or `160000` (submodule) across `A`/`M`/`D`/`R`/`T` (mapping regular-file `T`/`U` to `Modified`). List untracked candidates via `git ls-files -z --others --exclude-standard` and **filter them through containment checks before admitting them to the sidebar** (excluding untracked hidden paths and symlinks). Collect `tracked_paths` via `git ls-files -z -s` excluding `120000`/`160000`.
- Populate `merge_base: CommitSha` on `WorktreeSnapshot` and expose `GitPort::read_base_text(root: &WorktreeRoot, merge_base: &CommitSha, path: &str, max_bytes: usize) -> Result<BaseObject, GitError>` returning the closed enum `BaseObject::{Absent, Utf8Text(String), Unavailable(BaseUnavailableReason)}` where `BaseUnavailableReason` is `NonRegular | Oversized | Binary`. `GitCliAdapter::read_base_text` must execute without a shell using `--literal-pathspecs`, `-C <root>`, `--`, and `-z` (so `:`-prefixed containment-valid paths never invoke Git pathspec magic): (1) `git --literal-pathspecs -C <root> ls-tree -z <merge_base> -- <path>` (empty output or mode `040000` `tree`, such as a prior directory replaced by an `Added` regular file → `Absent`; any other mode outside `100644`/`100755` or non-`blob` → `Unavailable(NonRegular)`), (2) `git -C <root> cat-file -s <blob_oid>` (byte size `> max_bytes` → `Unavailable(Oversized)` before reading blob content), and (3) bounded read of `git -C <root> cat-file blob <blob_oid>` capped at `max_bytes` (NUL byte or invalid UTF-8 → `Unavailable(Binary)`, else `Utf8Text`). `Err(GitError)` from `read_base_text` degrades to non-blocking `HTTP 200` `BaseComparison::Unavailable { reason: "git_error", message }` (with a server warning log) rather than failing `GET /review/view/*path` with `HTTP 500`.

`review::containment` must reject `..`, empty/NUL/drive-prefix segments, and `.git` segments (case-insensitive), requiring either membership in `tracked_paths` (allowing tracked dotfiles and tracked `.gitignore` matches) or a visible non-ignored untracked regular file with **no hidden component in any segment**. It must open authorized files once without following symlinks (POSIX `O_NOFOLLOW` + `fstat` regular-file check), reading via `read_bounded_bytes_from_file(file, 2_097_152)` **before** NUL/UTF-8 checks. Rejections, symlinks, dirs, FIFO/socket/devices, missing non-deleted paths, and unreadable files collapse to uniform `HTTP 404` with zero leakage. Realizes `R1`, `R2`, `R3`, `R10`, `R11`.

### A4: Type-Anchored Domain Invariants

`review::types` must validate invariants at construction:

- `WorktreeRoot(PathBuf)`: canonical absolute directory.
- `BranchKey`: `Named(String)` storing full `refs/heads/<branch>` or `Detached` serialized as `"HEAD@detached"` (no collision with a branch named `HEAD@detached`).
- `SnapshotId(u64)`: monotonic per session. `CommitSha(String)`: 40/64 lowercase hex chars. `CommentId(String)`: CSPRNG hex via `getrandom`. `CommentBody(String)`: trimmed non-empty UTF-8. `Severity`: `Blocker | Question | Nit`.
- `SectionKey { heading_path: Vec<String>, occurrence: usize }`: preamble is `{ heading_path: [], occurrence: 0 }`; canonical persisted `section_key_id` is compact JSON of `[heading_path, occurrence]` (`serde_json::to_string(&(&key.heading_path, key.occurrence))`), preventing delimiter collisions.
- `LineRange { start_line: NonZeroUsize, end_line: NonZeroUsize }`: `start_line <= end_line`, checked against `1..=line_count` (`0`-byte file has `line_count = 0`, rejecting all ranges with `HTTP 400`).
- `Anchor`: `Section { path, heading_path, occurrence }` (Markdown only) | `Lines { path, start_line, end_line }` (non-Markdown UTF-8 text only, including `.puml` via source-line toggle) | `File { path }` (non-Markdown regular files only).
- `CommentState`: `Draft` (`"draft"`) | `Published { snapshot_sha: CommitSha, resolved: bool }` (`"published"`). Nesting `resolved: bool` inside `Published` makes resolved drafts unrepresentable at compile time. Repeated `publish` on `Published` returns `HTTP 200` preserving original `snapshot_sha`/`snippet`/`resolved`; `edit`/`delete` on `Published` returns `HTTP 409`.
- Wire/persisted `ReviewComment.resolved`: serialized as top-level `"resolved": false` for `Draft` and `"resolved": bool` for `Published`. Deserialization defaults a missing `"resolved"` field to `false` for legacy records and rejects corrupted `("draft", resolved: true)` with `TypeError::UnexpectedDraftResolved` (failing loudly per `ADR-029` I2). `ReviewRecord::set_comment_resolved(&mut self, id: &CommentId, resolved: bool) -> Result<(ReviewComment, bool), RecordMutationError>` permits toggling only on `CommentState::Published` (`Draft` → `HTTP 409`, unknown `id` → `HTTP 404`), returns `(comment, false)` for idempotent `HTTP 200` when the stored boolean already matches, and must not mutate `snapshot_sha`, `snippet`, `anchor`, `body`, `severity`, `created_at`, or `orphaned`. Request DTOs for comment `create`/`edit` must use `#[serde(deny_unknown_fields)]` so supplying `resolved` returns `HTTP 400`; the resolution toggle DTO must require a strict non-defaulted `resolved: bool` (omitted/`null`/non-boolean → `HTTP 400`).
- `MAX_SNIPPET_CHARS = 240`: `section` snippets truncate on a UTF-8 char boundary; `lines` snippets preserve normalized `start_line..=end_line` text (bounded by the 2 MB file cap); `file` stores `anchor_hash: null`, `snippet: null`. Realizes `R5`, `R6`, `R7`, `R8`.

### A5: AST Section Partitioning & Bounded `SnapshotCache`

`review::sections::partition_markdown_sections` must partition Markdown with `Parser::new_ext(body, LENS_OPTIONS).into_offset_iter()` (never regex) so `#` inside code blocks never splits sections, and record full-document `byte_range: Range<usize>` on `MarkdownSection` (`0..(frontmatter_raw.len() + first_heading_start)` for preamble; `(frontmatter_raw.len() + start)..(frontmatter_raw.len() + end)` for heading sections) so `review::diff` slices raw section text directly from `CachedFileEntry::Text.content` and `BaseObject::Utf8Text` with zero string duplication (16 bytes/section overhead). Frontmatter + text before the first heading forms the preamble (`[], 0`). `section_hash` is lowercase hex SHA-256 of `CRLF -> LF` normalized heading line + body with trailing spaces/tabs trimmed per line (`trim_end_matches([' ', '\t'])`). `lines` `anchor_hash` is SHA-256 of `CRLF -> LF` normalized `start_line..=end_line` (untrimmed). Line counts split on `\n` after `CRLF -> LF`, excluding a trailing final newline.

`SnapshotCache` must bind each `ReviewSnapshot` to its `BranchKey` and `merge_base: CommitSha`, retain at most `MAX_RETAINED_SNAPSHOTS = 16` snapshots and `MAX_SNAPSHOT_BYTES = 32 * 1024 * 1024`, evicting oldest-first while **never** evicting the active head. Each snapshot holds changed files plus bounded lazy `viewed_files` (for unchanged linked repo files opened via `/review/view/*path?snapshot_id=N`) and `base_comparisons` (for `OC-RW-6` base-diff payloads keyed by `path`) maps, both accounted in `MAX_SNAPSHOT_BYTES` and evicted oldest-first when full, so diagrams, base comparisons, and snapshot-pinned mutations resolve strictly against the displayed snapshot. Mutations, base-comparison lookups, and diagram fetches validate both `snapshot_id` presence and matching `BranchKey`, returning `HTTP 409` if unknown, evicted, or mismatched. Realizes `R3`, `R4`, `R5`, `R6`, `R9.1`, `R10`, `R11`.

### A6: Supervised Watcher, Broadcast & Branch-Switch Freeze

`review::watch` must poll on `POLL_INTERVAL = 500ms` (`ADR-007`) using a lightweight `WorktreeFingerprint` (`BranchKey`, `HEAD` SHA, `merge_base: CommitSha`, changed-file list/statuses, `(size, mtime)`) so advancing `base` invalidates cached snapshots and `base_comparisons` with zero extra Git invocations. On change, wait `COALESCE_WINDOW = 250ms` (capped at `MAX_COALESCE_DELAY = 1000ms`), build a new `ReviewSnapshot` in `spawn_blocking`, insert into `SnapshotCache`, recompute `orphaned` and `section_orders`, **persist updates to `ReviewStorePort` whenever `orphaned` flags or changed-file `section_orders` changed** (if not frozen), and broadcast a `ReviewEvent` (`tokio::sync::broadcast`, capacity `64`).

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
    "state": "draft", "resolved": false, "body": "<trimmed>",
    "anchor": { "kind": "section", "path": "<path>", "heading_path": [], "occurrence": 0 },
    "anchor_hash": "<sha256|null>", "snippet": "<str|null>",
    "snapshot_sha": "<sha|null>", "orphaned": false
  }]
}
```

(`anchor` uses `{"kind":"lines","path":"...","start_line":N,"end_line":M}` or `{"kind":"file","path":"..."}`; `published` comments always have non-null `snapshot_sha`; legacy records lacking `"resolved"` load as `false`, and corrupted `("draft", resolved: true)` is rejected with `TypeError::UnexpectedDraftResolved`.) Active sidebar `orphaned` counts must exclude `resolved == true` comments. `review::export` must exclude `resolved == true` comments by default unless `include_resolved: true` (CLI `--include-resolved` or HTTP `?include_resolved=true|false`, rejecting invalid HTTP query values with `HTTP 400`), and JSON exports (`schema_version: 1`) must include the additive `"resolved"` boolean field. Corrupted JSON, unknown `schema_version`, or unreadable files fail loudly without truncating. Per-key mutex yields sequential LWW on concurrent `draft` `edit` and concurrent `publish` resolution toggles, idempotent `HTTP 200` on concurrent `publish` (keeping first `snapshot_sha`/`snippet`), and `HTTP 409` when editing/deleting a comment published by another tab. Realizes `R6`, `R7`, `R8`, `R9.3`.

### A8: Standalone Router, Auth, Wire Schemas & Client Preservation

`review::routes::router` is isolated from `viewer::routes::router`, guarded by constant-time token middleware accepting `?token=` (for `EventSource`, navigation, and `<img>`) or `X-Lens-Token:` (`HTTP 401` before inspecting files/state). All responses set `Referrer-Policy: no-referrer` and `content_security_policy()`; API/SSE add `Cache-Control: no-store`. Rendered HTML passes through `viewer::capability::inject_capability` so `/review/diagrams/` `<img>` and `/review/view/` `<a>` carry `?token=`.

| Route | Request / Response Contract |
|---|---|
| `GET /` | Workbench HTML (`review.{js,css}`, shared `katex`/`mermaid`). |
| `GET /review/files` | Returns `base`, `branch`, `head_sha`, `snapshot_id`, `branch_frozen`, `specs_and_docs[]`, `code_and_tests[]`, section states, `orphaned` counts. |
| `GET /review/view/*path` | Native view for `?snapshot_id=` (default head): rendered Markdown (relative links → `/review/view/*`), standalone `.puml` (`Diagram`/`Source` modes), line-numbered source, optional lazily cached `base_comparison` (`OC-RW-6`, also embedded CSP-safely in initial HTML shell via `<script type="application/json" id="review-base-comparison">` with `<` escaped as `\u003c` and `>` escaped as `\u003e` so HTML5 `<!--`/`<script` sequences cannot break script parsing), or `HTTP 200` deleted/oversized/binary notice. Exact 5-step precedence: (1) `HTTP 401` (auth) → (2) uniform `HTTP 404` for snapshot-independent path validation (`normalize_view_path`: percent-encoding + `validate_relative_path` rejecting `..`, empty/NUL/drive-prefix, `.git`) → (3) `HTTP 409` for unknown/evicted/cross-branch `snapshot_id` (`parse_snapshot_id_param` + `resolve_view_snapshot`) → (4) uniform `HTTP 404` for snapshot-scoped `ContainedScope::allows` + `O_NOFOLLOW` regular-file check → (5) `HTTP 200` deleted/oversized/binary notice or rendered view with `base_comparison`. |
| `GET /review/diagrams/:snapshot_id/:diagram_key` | PlantUML SVG proxy (`ADR-017`); `HTTP 409` if evicted/branch-mismatched. |
| `GET /review/events` | SSE stream (`worktree_updated`, `branch_changed`, `state_synced`, `resync`). |
| `POST /review/context/reload` | Live `GitPort` branch-switch reload (`HTTP 200` new context or `HTTP 409` `base_incompatible`). |
| `POST /review/sections/reviewed` | `{ path, scope: { kind: "section", heading_path, occurrence } or { kind: "file" }, snapshot_id, reviewed?: bool (default true) }` → `{ path, snapshot_id, sections[], section_counts }`. |
| `GET/POST /review/comments` | List all comments; create draft `{ anchor, severity, body, snapshot_id }` (`#[serde(deny_unknown_fields)]`, rejecting `resolved`) → `HTTP 201 ReviewComment`. |
| `PATCH/DELETE /review/comments/:id` | Edit `{ body?, severity? }` (`#[serde(deny_unknown_fields)]`, rejecting `resolved`) or delete `draft` only (`HTTP 409` if `published`; `HTTP 404` if unknown). |
| `POST /review/comments/:id/publish` | `{ snapshot_id }` → `HTTP 200 ReviewComment` (idempotent). |
| `POST /review/comments/:id/resolve` | `{ resolved: bool }` (required strict boolean; no default) → `HTTP 200 ReviewComment` (idempotent; `HTTP 400` on omitted/`null`/non-boolean; `HTTP 404` unknown `id`; `HTTP 409` on `draft` or `branch_frozen`; persists and broadcasts `state_synced` only when changed; per-key mutex serializes concurrent toggles with LWW). |
| `POST /review/comments/publish-all` | `{ snapshot_id }` → `HTTP 200 { published[] }`. |
| `GET /review/export` | `?format=json|markdown&include_resolved=true|false` (defaults: `markdown`, `false`; invalid values → `HTTP 400`); `published` only. |
| `GET /review.{js,css}`, `/review-{ui,preservation,sse,comments,export-modal,diff,lightbox}.js`, `/viewer-media.js`, `/document-content.css`, `/katex.{css,js}`, `/mermaid.js` | Embedded assets (zero external CDNs). |

For `POST /review/sections/reviewed`, `reviewed: false` removes the targeted section key(s) from `ReviewRecord.sections` (for `scope.kind == "file"`, clearing all stored keys for that file; pruning empty per-file maps while retaining `section_orders`). Both `reviewed: true` and `reviewed: false` validate `path`, `snapshot_id`, `branch_frozen`, Markdown text eligibility, and `scope` identically; storage writes and `state_synced` broadcasts run only when stored state actually changed (returning idempotent `HTTP 200` when already `Unreviewed`, or rolling back cleanly on save failure).

In `review.js`, section and file controls render labels, `aria-pressed`, and disabled states per `R5` (sending `reviewed: false` when toggling off a `Reviewed` section or all-`Reviewed` file, and `reviewed: true` otherwise), and re-synchronize across all client transitions: initial render, toggle click response, `Apply & Stay Here` (`R4`), client-side file navigation (`navigateToUrl` / `popstate`, `R3`), and SSE `state_synced`, `branch_changed`, and `resync` / reconnect (`R9.2`, `A6`).

`review.js` `Apply & Stay Here` replaces document HTML in place while restoring scroll offset, active heading/`#L` anchor (nearest surviving parent or top if deleted), open `<details>`, and unsaved draft inputs; SSE reconnect uses `500ms` → `10s` exponential backoff without reload loops. Realizes `R1`, `R3`–`R7`, `R9.2`, `R9.3`.

### A9: Graceful Shutdown & Concurrent Session Drain

`ReviewSession` owns `shutdown_watch: tokio::sync::watch::Sender<bool>` plus `shutdown_sender: oneshot::Sender<()>`. `ReviewSession::stop()` must: (1) set `shutdown_watch` to `true` so open `/review/events` SSE streams close immediately, (2) signal `oneshot` to stop accepting new connections, (3) abort `watcher_task`, and (4) await `server_task` within `SHUTDOWN_DRAIN_TIMEOUT = 1000ms` (flushing any changed `orphaned`/`section_orders` and completing in-flight mutex-guarded atomic writes). `ServiceController::stop` must drain all retained `ManagedSession` handles **concurrently** (`join_all`) within `SHUTDOWN_DRAIN_TIMEOUT` (fitting inside `client.rs`'s `STOP_TIMEOUT = 3s`) and send `ServiceResponse::Stopped` **only after** draining finishes. Realizes `R9.4`, `ADR-024`.

### A10: Pure Base Comparison & Single-Column Unified Diff Engine (`src/review/diff.rs` + `review-diff.js`)

`src/review/diff.rs` must compute all `OC-RW-6` payloads purely in memory from the working-tree text and `BaseObject` (`A3`) using a bounded pure-Rust Myers/LCS unified-hunk builder (`3` context lines, `CRLF -> LF` normalized, bounded by the `2,097,152`-byte cap plus a deterministic edit-distance cap falling back to a single full-replacement hunk on pathological inputs so CPU and memory remain bounded). All diff presentations must be strictly **single-column** at every viewport width (never side-by-side).

- **Wire schema (`BaseComparison`, `#[serde(tag = "kind", rename_all = "snake_case")]`):**
  - `kind: "markdown"`: `{ kind: "markdown", has_changes: bool, sections: BTreeMap<section_key_id, { base_status: "unchanged" | "added" | "modified", hunks: UnifiedHunk[] }>, removed_sections: [{ key_id, heading_path, occurrence, title, markdown }] }`
  - `kind: "source"`: `{ kind: "source", has_changes: bool, hunks: UnifiedHunk[], changed_new_lines: usize[] }`
  - `kind: "unavailable"`: `{ kind: "unavailable", reason: "non_regular" | "oversized" | "binary" | "git_error", message: String }` (shared across both Markdown and non-Markdown fallbacks)
  - Shared `UnifiedHunk`: `{ old_start: usize, old_count: usize, new_start: usize, new_count: usize, lines: DiffLine[] }`; shared `DiffLine` (`#[serde(rename_all = "snake_case")]`): `{ kind: "context" | "added" | "removed", old_line: Option<usize>, new_line: Option<usize>, text: String }`.
- **Markdown comparison (`R10`):** For changed Markdown files, partition `BaseObject::Utf8Text` with `review::sections::partition_markdown_sections` and slice raw section text via `MarkdownSection.byte_range` (`old_path` for `Renamed`; all sections `added` for `BaseObject::Absent`; unchanged linked files return `has_changes: false` with all sections `unchanged` without invoking `GitPort`). Return per-section `base_status` (`unchanged | added | modified`), per-section `hunks` for `added`/`modified` sections, and read-only `removed_sections[]` without creating or mutating `R5` or `R6` state. On `BaseObject::Unavailable(_)` or `Err(GitError)`, return `kind: "unavailable"` with the non-blocking `Base diff unavailable` notice and omit `Changed Only`, `Next Changed`, and per-section `Diff` toggles.
- **Non-Markdown text comparison (`R3`, `R11`):** Covers every authorized non-Markdown UTF-8 text file (`Code & Tests`, non-Markdown `Specs & Docs` such as `.json`/`.yaml`/`.txt`, and standalone `.puml` when viewed in `Source` mode). Emit `kind: "source"` with single-column `hunks` and `changed_new_lines` for `Full File` gutter markers. Unchanged linked files and zero-textual-change `renamed` (`git mv`) or mode-only `modified` (`chmod +x`) files emit `has_changes: false` (`Full File` only, no `Diff` toggle). On `BaseObject::Unavailable(_)` or `Err(GitError)`, return `kind: "unavailable"` and fall back to `Full File` mode with the non-blocking `Base diff unavailable` notice. `deleted` files and working-tree oversized/binary files return their `R3` notice before invoking `GitPort::read_base_text`.
- **DOM comment-anchor contract & deep-linking (`R6`, `R11`):** Single-column `Diff` tables render `3` columns (`old line #`, `new line #`, `code`) and `Full File` tables render `2` columns (`line #`, `code`) plus changed-line gutter indicators. Tag only existing working-tree rows (`Context` and `Added` in `Diff`; all rows in `Full File`) with `data-commentable-line="<new_line_no>"` (omitting it on `Removed` `-` rows so deleted lines are read-only with no comment trigger and `R6`/`R7` `lines` anchor schemas remain unchanged). `review-comments.js` must compute inline comment-row `td.colSpan = row.cells.length` dynamically instead of hardcoding `2`. Deep-linking `#L<n>` or `#L<n>-L<m>` must automatically switch to `Full File` when any target line lies outside visible `Diff` hunks, scrolling target lines clear of `--review-sticky-offset`. Realizes `R3`, `R6`, `R10`, `R11`.

### A11: Responsive Mobile Shell, Sticky Header, Section Controls & Isolated SVG Lightbox

UI state, responsive behavior, export controls, and diagram zooming remain modularized across `review-ui.js`, `review-comments.js`, `review-export-modal.js`, `review-diff.js`, `review-lightbox.js`, and `review.css` with zero external CDNs and strict CSP compliance:

- **Sticky file header & banner stacking (`R12`, `R10`):** `.review-file-header` must remain sticky at the top of the document pane across all viewports (hosting file path, status, `Changed Only`, `Next Changed`, `Unreviewed Only`, `Next Unreviewed`, `Diff`/`Full File`, and `Mark File Reviewed`), stacking cleanly with `#review-banners` (`R4`, `R9.2`) and writing their combined live height to `--review-sticky-offset` to drive `scroll-margin-top` on headings and `#L` rows. Desktop (`> 768px`) keeps the persistent two-column sidebar (no `Files` toggle) and pins the sticky file header permanently visible. Narrow viewports (`<= 768px`) replace the sidebar with a slide-over drawer (`Files` button with `aria-expanded` & `aria-controls`, backdrop, `Escape`/backdrop/file-select dismissal with focus restore) and hide the sticky file header past `48px` downward scroll via CSS `transform` (zero layout height collapse / zero scroll shift), restoring immediately on scroll-up, top-of-document, drawer open, editor focus, banner arrival, or viewport rotation `> 768px` (ignoring programmatic smooth scrolls during `Next Changed`, `Next Unreviewed`, or `#L` jumps).
- **Markdown section top bar & bottom footer (`R12`, `R10`, `R5`, `R6`):** `review-ui.js` must render explicit `data-section-top-actions` (reading status pill, `Added vs base`/`Changed vs base` badge, eligible `Diff`/`Rendered` toggle, and `Add Comment` slot) and `data-section-footer-actions` (`Add Comment` slot + `Mark Reviewed`/`Mark Unreviewed` directly above `.review-section-comments`) in both `Rendered` and `Diff` modes. `review-comments.js` mounts `Add Comment` into both slots targeting one shared draft editor per section (scrolling below `--review-sticky-offset` and preserving unsaved text on repeat clicks; disabling both buttons when branch-frozen), collapses `resolved` comments behind **`Show Resolved (N)`** with **`Reopen`** (keeping resolved orphaned comments inspectable/reopenable while excluding them from active sidebar `orphaned` counts), and delegates the Export modal (with `Include resolved` toggle) to `review-export-modal.js`. Base-change styling leaves `unchanged` sections at full contrast (`R10`) and keeps `added`/`modified` container left-border accents visually distinct from `R5` `Reviewed` and `Updated` states.
- **Isolated SVG zoom lightbox & inline mobile media (`R13`):** `viewer-media.js` sets passive `data-diagram-ready="1"` on loaded PlantUML `<img>` and rendered Mermaid `<svg>` elements (cleared on error/retry). `review-lightbox.js` (review-only, zero inline `<script>`, zero unescaped HTML) attaches click and `Enter`/`Space` handlers strictly to `[data-diagram-ready="1"]` (never to failed renders), opening a `role="dialog"` `aria-modal="true"` overlay that reuses the loaded image or clones the inline SVG with namespaced `<defs>` IDs (zero `/review/diagrams/` re-fetch). It supports two-finger pinch-to-zoom, pointer drag panning, `+`/`-`/`Reset`/`Close` buttons, `Escape`/backdrop dismissal restoring focus to the triggering diagram, and portrait ↔ landscape re-fit. Wide display-math containers (`.math-display`) scroll horizontally inside their own container with zero document-level overflow. Realizes `R5`, `R6`, `R7`, `R10`, `R12`, `R13`.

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
| Snapshot-independent invalid/traversal/`.git` path combined with evicted `snapshot_id` | Uniform `HTTP 404` (`normalize_view_path` runs in step 2 before `snapshot_id` checks in step 3; cross-branch `snapshot_id` returns `HTTP 409` in step 3 before snapshot-scoped `ContainedScope::allows` in step 4). |
| Corrupted persisted comment with `("draft", resolved: true)` | Fails loudly on load with `TypeError::UnexpectedDraftResolved` without truncating persisted JSON. |
| Invalid `scope`/anchor pairing, non-boolean `reviewed`, missing/null/non-boolean `resolved` on `/resolve`, `resolved` on `create`/`edit`, invalid `include_resolved` query param, empty body, invalid severity, `start > end`, `end > line_count`, unknown section key | `HTTP 400`. |
| `edit`/`delete` on `published`, `/resolve` on `draft`, or write while `branch_frozen` | `HTTP 409` (no mutation, zero duplicates). |
| Repeated `publish` on `published` | `HTTP 200` preserving original `snapshot_sha` and `snippet`. |
| Repeated same `resolved` boolean on `published` | Idempotent `HTTP 200` with no state mutation or redundant `state_synced` broadcast. |
| Valid UTF-8 working-tree file (`<= 2 MB`) whose `merge-base` entry is binary, invalid UTF-8, `> 2 MB`, non-regular (symlink/submodule; `040000` tree maps to `Absent`), or fails `GitPort::read_base_text` | `HTTP 200` rendering working-tree file with `BaseComparison::Unavailable` (`reason: "binary" | "oversized" | "non_regular" | "git_error"`), non-blocking `Base diff unavailable` notice, and diff controls omitted; never reads past `2,097,152` bytes. |
| Failed PlantUML or Mermaid diagram render | Inline error + collapsible source disclosure only; `data-diagram-ready` omitted and no lightbox trigger attached. |
| Older daemon rejecting `ServiceRequest::Review` | Client maps unexpected EOF/decode failure to `lens stop` hint. |
| State dir inside worktree/`git-common-dir`, unwritable, or corrupt JSON | Non-zero exit on `stderr` (empty `stdout` on `export`); zero repo/`.git/` writes. |
| Branch switch & incompatible `--base` reload | Freeze old context; emit `branch_changed`; reload returns `HTTP 409 base_incompatible` with zero corruption. |
| Offline `lens review export` missing/disallowed file | Emit `orphaned: true` without mutating JSON; on read error, retain persisted `orphaned` and exit `0`. |
| Open SSE stream during `lens stop` | `shutdown_watch` closes SSE; concurrent drain finishes within `1000ms` before `Stopped` reply. |
