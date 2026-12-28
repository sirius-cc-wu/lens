---
type: "Feature Specification"
title: "Agent-Pushed Card Inbox, Essence Progress Deck, and Mobile PWA Requirements"
description: "Prescriptive black-box requirements, card lifecycle, system sequence diagrams, and external operation contracts for lens deck, pairing cookie auth, lens card CLI with blocking waiters, Waiting for You and Essence Progress PWA views, and isolated per-card review workbench with Complete Review."
id: "REQ-WORKTREE-DECK"
status: "proposed"
tags: [requirements, specification, worktree-deck, cards, essence, pwa, pairing]
generated: { by: "agent/thinker", at: "2026-12-28T08:15:00+08:00" }
---

# Agent-Pushed Card Inbox, Essence Progress Deck, and Mobile PWA Requirements

Provenance: [`PROP-AGENT-PUSHED-CARD-INBOX`](../proposals/agent-pushed-card-inbox-and-mobile-pwa.md) · [`REQ-REVIEW-WORKBENCH`](review-workbench.md) · [`VISION`](../../VISION.md) · [`glossary.md`](../glossary.md)

## 1. Purpose, Scope, Boundary & Journey

`lens deck` provides a human-pulled (zero push notifications) inbox of agent-pushed cards over a single-port loopback gateway (`127.0.0.1:<port>`), reached privately over `HTTPS` via `tailscale serve` (or directly on loopback for local checks). It serves an installable Progressive Web App (`PWA`) with **Waiting for You** (actionable cards) and **Essence Progress** (status-only 3-alpha snapshots), storing all state outside target Git repositories with owner-only `0700`/`0600` permissions. Coding agents push artifacts exclusively through the `lens card` CLI without agent-specific API coupling or human working-tree management. Standalone `lens <path>` and `lens review` remain unchanged.

```mermaid
flowchart LR
    Agent["Coding Agents (CLI)"] -->|"lens card push / wait / list / export"| CLI["lens CLI"]
    CLI <-->|"local IPC"| Daemon["Per-User Lens Service"]
    Daemon <--> Store["Owner-Private External State"]
    Daemon <-->|"loopback proxy"| TS["tailscale serve (HTTPS in tailnet)"]
    TS <-->|"HTTPS + session cookie"| PWA["Phone PWA / Desktop Browser"]
```

### Non-Goals

- No push notifications, permission prompts, badges, webhooks, `ntfy`, shell hooks, or push relays.
- No native Android APK, GitHub PR sync, CI polling, background `git fetch`, or hosted review submission.
- No directory crawling, repository registry, side-by-side diffs, or writes inside any target repository or `.git/`.
- No agent-authored HTML/JS frames, cloud hosting, cross-machine repo syncing, multi-host switcher, or public `tailscale funnel`.
- No interactive decision cards (such as scope or blast-radius selectors, outside the closed `{review, progress}` set in `D3`), chat UI, editor, terminal, or agent runner.

### Terms

- **Deck gateway:** Dedicated `127.0.0.1:<port>` listener serving pairing, PWA shell, inbox, progress view, and `/cards/<id>/...` mounts.
- **Pairing code:** In-memory, single-use secret (`>= 128` bits, `300s` TTL) exchanged once via `POST /pair`.
- **Paired device session:** Revocable browser session stored only as a salted cryptographic hash and sent via `HttpOnly; Secure; SameSite=Strict` cookie.
- **Actionable card (`review`):** Pushed card targeting one `(worktree, branch)` context; stays in **Waiting for You** until `completed` or `dismissed` (clicking **Defer** moves it to the back of **Waiting for You** while keeping it `waiting`).
- **Progress snapshot (`progress`):** Status-only typed JSON keyed by `(project_id, initiative_id)` with ID `progress:<project_id>:<initiative_id>`.
- **Waiter:** Blocking `lens card push --wait` or `lens card wait <id>` call waiting on a `review` card revision.

### Happy-Path Journey

1. Human runs `lens deck` and exposes `http://127.0.0.1:<port>` privately through `tailscale serve`.
2. Human runs `lens deck pair --origin https://host.ts.net --label phone`, completes `/pair`, receives a persistent cookie, and installs the PWA.
3. Agent runs `lens card push --kind review --title Review-auth --wait` (and optionally pushes a `progress` snapshot separately).
4. Phone and desktop update live: **Waiting for You** shows the `review` card; **Essence Progress** shows the 3-alpha snapshot.
5. Human opens `/cards/<id>/...`, inspects rendered specs/diagrams/single-column diffs, adds comments (or none), and clicks **Complete Review**.
6. Lens publishes remaining drafts for that card's `(worktree, branch)`, retires the card live, and unblocks the waiter with exit `0` and JSON export.

### Stopped-Gateway CLI Matrix

| Command | Behavior When Deck Gateway Is Stopped |
|---|---|
| `lens deck` | Starts or reuses per-user service and binds gateway (`D1`). |
| `lens deck status [--json]` | Never auto-starts; prints stopped state (with offline counts if readable) and exits non-zero (`D1`). |
| `lens deck pair` | Never auto-starts; exits non-zero on `stderr` instructing `lens deck` (`D2`). |
| `lens deck devices [--json]` | Offline-capable; reads persisted state without starting service (`D2`). |
| `lens deck revoke` | Offline-capable; updates persisted store directly (`D2`). |
| `lens card push` | Fails closed on `stderr` instructing `lens deck` (`progress --wait` returns `not_waitable` first) (`D3`, `D6`). |
| `lens card wait` | Applies `D6` precedence (returns `not_waitable`, `superseded`, or terminal outcome immediately; else exits non-zero with `service_stopped`). |
| `lens card list` / `export` | Offline-capable; reads persisted state without starting service (`D3`). |

## 2. Prescriptive Rules & Example Mapping

### D1: Dedicated Single-Port Deck Gateway (`lens deck`)

`lens deck [--port <PORT>]` must resolve the port in order: (1) `--port <PORT>`, (2) `LENS_DECK_PORT`, (3) `4193`. Invalid ports (`0`, `> 65535`, non-numeric) must exit non-zero on `stderr` without binding. It must bind exclusively on `127.0.0.1:<port>`, leave standalone `lens <path>` and `lens review` sessions untouched, and print `http://127.0.0.1:<port>` plus a `tailscale serve --bg http://127.0.0.1:<port>` hint to `stdout` without invoking `tailscale`.

- When the gateway is already running and neither `--port` nor `LENS_DECK_PORT` is set—or the resolved port equals the active port—`lens deck` must validate the resolved deck state directory (`D8`) and verify it matches the running gateway's active deck state directory before reusing the gateway idempotently and exiting `0`.
- When the gateway is already running and an explicit `--port` or `LENS_DECK_PORT` resolves to a *different* port—or the resolved deck state directory differs from the active deck state directory—`lens deck` must fail loudly on `stderr` naming the mismatch and instructing `lens stop`—never silently ignoring the port or state directory or stopping active sessions.
- Port bind conflicts with another process must exit non-zero on `stderr` naming the port.
- `lens deck status [--json]` must report `running`, `url`, `port`, `paired_device_count`, `waiting_card_count`, and `progress_initiative_count`. `--json` must emit `{"schema_version":1,"running":bool,"url":"...|null","port":N|null,"paired_device_count":N,"waiting_card_count":N,"progress_initiative_count":N}` (reading persisted counts offline when stopped and readable, else `0` only if store does not yet exist; failing loudly on corrupt state). Exit `0` when running, non-zero when stopped.
- `deck` and `card` as the first positional arg must select those subcommands; `./deck` and `./card` must target literal paths.

- **Ex 1.1:** Default `lens deck` binds `127.0.0.1:4193`, prints URL and `tailscale serve --bg http://127.0.0.1:4193`, and leaves active `lens review` intact.
- **Ex 1.2:** `LENS_DECK_PORT=4200 lens deck` binds `4200`; `--port 4205` overrides `LENS_DECK_PORT`.
- **Ex 1.3 (fail):** While running on `4193` with state directory `A`, `lens deck --port 4200`, `LENS_DECK_PORT=4200 lens deck`, `LENS_STATE_DIR=B lens deck`, and `LENS_STATE_DIR=/repo/wt lens deck` all exit non-zero on `stderr` naming the conflict and suggesting `lens stop` (or rejecting the inside-repo path).
- **Ex 1.4 (fail):** `--port 0`, `--port 70000`, `--port abc`, or a port held by another process exits non-zero on `stderr`.
- **Ex 1.5:** `lens ./deck` and `lens ./card` open literal paths; `lens deck status --json` exits `0` (`"running":true`) when running and non-zero (`"running":false`) when stopped.

### D2: One-Time Device Pairing, Cookie Auth & Fail-Closed Access

`lens deck pair [--origin <ORIGIN>] [--label <LABEL>]` must require a running gateway, generate a CSPRNG single-use pairing code (`>= 128` bits, `300s` TTL, held hashed in memory and cleared on `lens stop`), print the manual code to `stdout`, and—when `--origin` is supplied or a prior bare pairing origin is persisted—print `<origin>/pair?code=<code>`. `--origin` must be a bare origin (`https://` or loopback `http://127.0.0.1[:port]` / `http://localhost[:port]`, no path beyond optional `/`, no query, no fragment, no userinfo). Invalid origins or stopped gateways must exit non-zero on `stderr` without creating a code.

- `GET /pair` (including `?code=<code>`) must render the pairing form and **must not** consume the code. Only `POST /pair` may atomically consume a valid, unexpired code, persist a paired device session using only a salted cryptographic hash (never raw tokens), record `last_pairing_origin` (when `--origin` was used), set an `HttpOnly; Secure; SameSite=Strict` cookie, and redirect cleanly to `/` (stripping `?code=` from history/bookmarks).
- Expired, malformed, unknown, or replayed codes must return `HTTP 401` with no cookie. Repeated failed `/pair` attempts must return `HTTP 429` without revealing code existence.
- `lens deck devices [--json]` must list devices ordered by `paired_at` asc, `id` asc without secrets (`{"schema_version":1,"devices":[{"id":"...","label":"...","paired_at":"...","last_seen_at":"..."}]}`). Default `label` is `"unnamed-device"`; `last_seen_at` initializes to `paired_at` and persists on authenticated requests (throttled at most once per `60s`).
- `lens deck revoke <device-id>` and `lens deck revoke --all` must invalidate matching sessions immediately, returning `HTTP 401` on subsequent requests **and immediately closing already-open SSE streams** held by those sessions. Unknown `<device-id>` must exit non-zero on `stderr`.
- **Fail-closed boundary:** Every HTTP route and SSE stream except unauthenticated PWA assets (`/manifest.webmanifest`, bundled icons, `/sw.js`, `/offline.html`) and `/pair` must verify the session cookie in constant time and return `HTTP 401` before inspecting cards, snapshots, worktrees, or store. Lens must never authenticate via `Tailscale-User-Login` or proxy headers alone, must never embed **session tokens** in URLs, bookmarks, or `/manifest.webmanifest`, and must set restrictive CSP (zero external CDNs, zero inline `<script>`), `Referrer-Policy: no-referrer`, and `Cache-Control: no-store` on API, HTML, and SSE responses.

- **Ex 2.1:** Pairing `phone` and `laptop` creates two independent sessions active simultaneously; `GET /pair?code=<code>` does not consume the code before `POST /pair`.
- **Ex 2.2 (fail):** Replaying a consumed code or submitting a code older than `300s` returns `HTTP 401` with no cookie.
- **Ex 2.3:** `lens deck revoke <phone-id>` immediately closes the phone's open SSE stream and returns `HTTP 401` on its next request while `laptop` stays authorized.
- **Ex 2.4 (fail):** `GET /deck/cards` or `GET /deck/events` with no cookie and `Tailscale-User-Login: alice@example.com` returns `HTTP 401`.
- **Ex 2.5 (fail):** `--origin http://100.64.0.10:4193`, `--origin https://host.ts.net/extra?x=1`, `--origin ftp://host`, or `lens deck pair` while stopped exits non-zero on `stderr`.
- **Ex 2.6 (fail):** Repeated invalid `POST /pair` attempts return `HTTP 429` without leaking code validity; `lens deck revoke no-such-id` exits non-zero on `stderr`.

### D3: Agent-Pushed Card CLI (`lens card`) & Closed Kinds

`lens card` must expose `push`, `wait`, `list`, and `export`.

- **Closed kinds & running gateway:** `push` must accept `--kind review` or `--kind progress` only; missing, unknown, or unsupported kinds (including `decision`) must fail closed on `stderr` with zero mutation. Pushing cross-kind flags (`--payload`/`--file` with `--kind review`; `--title`/`--base`/`--id`/`--project`/`--initiative`/`--summary`/positional `PATH` with `--kind progress`) must fail closed on `stderr`. Except for `progress --wait` (which returns `not_waitable` immediately per `D6`), `push` must require a running deck gateway and fail loudly on `stderr` instructing `lens deck` when stopped.
- **Payload bound:** Both `progress` JSON inputs (`--payload <json|->` or `--file <path>`, mutually exclusive) and serialized `review` push metadata (`title` + `project` + `initiative` + `summary`) must not exceed `65,536` bytes (`64 KiB`). Larger inputs must fail closed on `stderr` with an explicit size error and zero silent truncation.
- **Card identifier grammar:** Valid `--id`, `project_id`, and `initiative_id` values must match `^[A-Za-z0-9][A-Za-z0-9._-]*$` with no `..` substring (rejecting `.`, `..`, leading dots, `:`, whitespace, and path separators).
- **`review` push:** `lens card push --kind review --title <TITLE> [PATH] [--base <REF>] [--id <CARD-ID>] [--project <PROJECT>] [--initiative <INITIATIVE>] [--summary <TEXT>] [--wait [--timeout <SECONDS>]] [--json]` must validate `PATH` (default: cwd) as a non-bare Git worktree with resolvable `base` (`REQ-REVIEW-WORKBENCH` `R1`/`R2`), require non-empty trimmed `title`, and pin the active branch context. `--json` is always the boolean JSON output-format flag across all `lens card` and `lens deck` commands (without `--wait`, non-`--json` prints `<card-id>`; `--json` emits `{"schema_version":1,"card":{...}}`).
  - Omitting `--id` assigns a unique card ID (`status: "waiting"`, `revision: 1`, `queue_at: created_at`, `resolved_at: null`).
  - Explicit `--id` matching a `waiting` `review` card for the **same** `(worktree, branch, base)` must update it in place (`revision + 1`, keeping `id`, `created_at`, and `queue_at` fixed, updating `updated_at` and metadata) and unblock any prior waiter with `superseded`. Changing `worktree`, `branch`, or `base` on an existing `--id`, matching a terminal card (`completed`, `dismissed`), or matching a `progress:...` ID must fail closed on `stderr` with zero mutation.
  - Pushing a **different** `--id` while another `waiting` `review` card already targets the exact same `(worktree, branch)` must fail closed on `stderr` naming the existing card ID (suggesting `--id <existing-id>` to supersede).
- **`progress` push:** `lens card push --kind progress (--payload <json|-> | --file <path>) [--json]` must enforce a strict JSON schema rejecting unknown keys at **every** nesting level (top-level, `alphas`, alpha object, item object): valid `project_id` and `initiative_id`, non-empty trimmed `project_title` and `initiative_title`, and exact 3-key `alphas` (`requirements`, `software_system`, `work`) where each alpha has non-empty trimmed `state` and `items: [{ label: non-empty trimmed string, status: "done" | "in_progress" | "pending" }]`. Canonical ID is `progress:<project_id>:<initiative_id>`. Upserts preserve `created_at` and advance `updated_at` without touching **Waiting for You**.
- **Card JSON schemas:**
  - `review`: `{"id":"...","kind":"review","title":"...","project":"...|null","initiative":"...|null","summary":"...|null","worktree":"...","base":"...","branch":"...","status":"waiting|completed|dismissed","revision":N,"created_at":"...","queue_at":"...","updated_at":"...","resolved_at":"...|null"}` (RFC 3339 UTC timestamps).
  - `progress`: `{"id":"progress:<p>:<i>","kind":"progress","project_id":"...","initiative_id":"...","project_title":"...","initiative_title":"...","alphas":{"requirements":{"state":"...","items":[{"label":"...","status":"done|in_progress|pending"}]},"software_system":{...},"work":{...}},"created_at":"...","updated_at":"..."}`.
- **Offline `list` & `export`:**
  - `lens card list [--kind review|progress] [--status waiting|completed|dismissed] [--json]` runs offline (zero daemon startup). `--status` with `--kind progress` must fail closed on `stderr`; `--status` without `--kind` filters to `review` cards with that status. `--json` emits `{"schema_version":1,"cards":[{...}]}`. `--kind progress` orders by `updated_at` desc, `project_id` asc, `initiative_id` asc; all other listings order by `queue_at` asc, `id` asc (using `created_at` for `progress` cards in mixed listings).
  - `lens card export <card-id> [--json | --markdown] [--include-resolved]` runs offline with mutually exclusive format flags (default: `--markdown`). For `review` cards, JSON emits `{"schema_version":1,"kind":"review","card":{...},"review_export":{...}}` reusing `REQ-REVIEW-WORKBENCH` `R7` schema v1: `completed` cards filter from their immutable persisted `published` comment snapshot (`resolved` excluded unless `--include-resolved` is set, never drifting from later cards); `waiting`/`dismissed` cards read `published` comments from the canonical review store (`$LENS_STATE_DIR` → `$XDG_STATE_HOME/lens/review` → `$HOME/.local/state/lens/review`; `draft` comments are **never** emitted). For `progress` cards, JSON emits `{"schema_version":1,"kind":"progress","card":{...}}` and `--include-resolved` must exit non-zero on `stderr`. Unknown `<card-id>`, conflicting flags, or corrupt state must exit non-zero on `stderr` with empty `stdout`.

- **Ex 3.1:** Pushing `--kind review --title "Review auth" --json` creates a `waiting` card (`revision: 1`) and prints `{"schema_version":1,"card":{...}}` with `id`, `revision`, and `status`.
- **Ex 3.2:** Re-pushing `--id auth-spec` while `waiting` on the same `(worktree, branch, base)` sets `revision: 2` and unblocks the `revision: 1` waiter with `superseded`.
- **Ex 3.3 (fail):** Re-pushing a `completed` `--id`, changing `worktree`/`branch`/`base` on an existing `--id`, pushing a second distinct `waiting` ID for the same `(worktree, branch)`, supplying `--id .` / `--id ../bad` / `--id a:b`, passing cross-kind flags, or pushing while the gateway is stopped exits non-zero on `stderr` with zero mutation.
- **Ex 3.4:** Pushing a valid `progress` snapshot twice upserts `progress:<project_id>:<initiative_id>`, preserving `created_at` and leaving **Waiting for You** unchanged.
- **Ex 3.5 (fail):** `--kind decision`, `--kind unknown`, extra top-level/alpha/item keys, invalid item status `"blocked"`, or malformed JSON exits non-zero on `stderr` keeping the prior snapshot intact.
- **Ex 3.6 (fail):** A `70,000`-byte `--payload`/`--file` input or `review` metadata payload exits non-zero on `stderr` naming the `65,536`-byte limit without truncating or persisting.
- **Ex 3.7:** After `lens stop`, `lens card export <review-id> --json` emits `published` comments only (never `draft`, excluding `resolved` unless `--include-resolved`); completing a card freezes its `published` comments for both default and `--include-resolved` exports. `--json --markdown`, `--kind progress --status waiting`, or `--include-resolved` on a `progress` card exits non-zero on `stderr` with empty `stdout`.

### D4: Calm Two-View Mobile PWA & Installability

The gateway must serve unauthenticated `/manifest.webmanifest` (`display: "standalone"`, `start_url: "/"`, zero secrets), bundled PNG/SVG icons, and minimal `/sw.js` enabling Android Chrome/desktop installation and a clean host-offline fallback when unreachable.

- `/sw.js` must cache **only** unauthenticated public shell assets (`/manifest.webmanifest`, icons, `/offline.html`) and **must not** store authenticated deck HTML, API responses, card payloads, or worktree content in `CacheStorage`.
- Lens must never request notification permissions, display badges, register Web Push, or load external CDNs.
- Two top-level tabs:
  - **`Waiting for You (N)`:** Lists only `waiting` `review` cards in queue order (`queue_at` asc, `id` asc; initialized to `created_at` and bumped when deferred) with title, optional project/initiative, kind, worktree/branch summary, timestamp, and `Open` / `Defer` / `Dismiss`. Empty state: `No cards waiting for you`.
  - **`Essence Progress`:** Lists `progress` snapshots (`updated_at` desc, `project_id` asc, `initiative_id` asc) showing three closed alpha cards (**Requirements**, **Software System**, **Work**), each with `state` and `items` (`done`, `in_progress`, `pending`).
- All agent-supplied strings must render strictly as escaped text (never raw HTML/script). Narrow viewports (`<= 768px`) must use a single vertical column with zero document-level horizontal overflow; desktop (`> 768px`) stays clean with no side-by-side diffs.

- **Ex 4.1:** Unauthenticated `GET /manifest.webmanifest`, icons, and `/sw.js` return `HTTP 200` with zero secrets; after loading authenticated cards, `CacheStorage` contains zero card/API/worktree entries.
- **Ex 4.2:** With 2 `waiting` `review` cards and 1 `progress` snapshot, `Waiting for You (2)` shows oldest first and `Essence Progress` shows 3 alpha cards.
- **Ex 4.3:** With 0 `waiting` cards and 1 `progress` snapshot, `Waiting for You (0)` shows `No cards waiting for you` while `Essence Progress` stays populated.
- **Ex 4.4 (fail safety):** A `progress` label containing `<script>alert(1)</script>` renders literally with zero script execution.
- **Ex 4.5:** At `390x844`, both views have `scrollWidth <= innerWidth`; when the host is unreachable, `/sw.js` shows the offline fallback without reload loops.

### D5: Card Lifecycle & Isolated `/cards/<id>/...` Review Mount

Opening a `waiting` `review` card mounts the full [`REQ-REVIEW-WORKBENCH`](review-workbench.md) (`R3`–`R13`) workbench scoped to that card's push-time `(worktree, base, branch)` under `/cards/<id>/...`, authenticated via the deck session cookie (zero `?token=` URL parameters). Each card mount stays isolated from standalone viewer/review URLs and tokens and from other `(worktree, branch)` pairs; it shares the canonical external `(worktree, branch)` review store so drafts and published comments stay consistent with `lens review export`. **Override of `R9.2` context reload:** `/cards/<id>/...` remains pinned to its push-time `branch` and must not switch context on reload after a branch switch.

- Card action bar provides **`Complete Review`**, **`Defer`**, and **`Dismiss`**:
  - **`Complete Review`** must require the active card `revision` and the displayed `snapshot_id`. Missing/unknown/evicted/cross-branch `snapshot_id`, stale `revision` (after in-place supersede), branch switch, or unreadable/deleted worktree must fail closed with `HTTP 409` without publishing drafts or mutating the card. Otherwise it publishes remaining `draft` comments for that `(worktree, branch)` (or records zero-comment approval), transitions `waiting` to `completed`, sets `card.resolved_at` and `card.updated_at` to the RFC 3339 UTC resolution timestamp, persists the card's immutable full `R7` `published` comment snapshot (including `resolved: true` comments, never `draft`) so `lens card export <id> [--include-resolved]` filters deterministically from that frozen snapshot, broadcasts `card_resolved`, and unblocks active waiters with exit `0` and the default `resolved`-excluded `review_export` view (`D6`).
  - **`Defer`** must check matching `revision` (else `HTTP 409`), leave `status: "waiting"`, `resolved_at: null`, any `draft` comments, and any active waiters untouched, update `card.queue_at` and `card.updated_at` to the current RFC 3339 UTC timestamp (moving the card to the back of **Waiting for You**), and broadcast `card_updated`. **`Defer`** must stay usable even when the worktree was deleted or switched branches.
  - **`Dismiss`** must check matching `revision` (else `HTTP 409`), transition `waiting` to `dismissed` **without publishing any `draft` comments**, set `card.resolved_at` and `card.updated_at` to the RFC 3339 UTC resolution timestamp, broadcast `card_resolved`, and unblock waiters with non-zero exit (`outcome: "dismissed"`). **`Dismiss`** must stay usable even when the worktree was deleted or switched branches.
- Mutating any terminal card returns `HTTP 409`; visiting `/cards/<id>/...` for a terminal card renders a read-only summary with no active controls.
- `/cards/<id>/...` and `resolve_card` return `HTTP 401` without a valid cookie and `HTTP 404` with a valid cookie for unknown IDs **and** any non-`review` card ID (including existing `progress:<project_id>:<initiative_id>` IDs).
- Deleted/unreadable `waiting` card worktrees render an inline unavailable-worktree notice with **`Defer`** and **`Dismiss`** intact while other cards and **Essence Progress** remain usable.

- **Ex 5.1:** Saving 1 `draft` comment and clicking **`Complete Review`** publishes it, retires the card to `completed`, and includes it in `review_export`.
- **Ex 5.2:** Clicking **`Complete Review`** with zero comments retires the card to `completed` with `comments: []`.
- **Ex 5.3:** Clicking **`Defer`** on the top card moves it to the back of **Waiting for You**, keeping `status: "waiting"`, any `draft` comments unpublished, and active waiters blocked. Clicking **`Dismiss`** retires the card to `dismissed` while keeping `draft` comments unpublished (excluded from both `lens card export` and `lens review export`) and unblocking waiters with `"dismissed"`.
- **Ex 5.4 (fail):** Repeat `complete`/`defer`/`dismiss` on a terminal card, stale `revision`, or missing/evicted `snapshot_id` on `complete` returns `HTTP 409`; after a mid-review commit or branch switch, `complete` binds strictly to the displayed `snapshot_id` (or returns `HTTP 409` on branch switch) while `Dismiss` still succeeds.
- **Ex 5.5 (fail):** `/cards/no-such-card/` and `/cards/progress:lens:deck/` return `HTTP 401` unauthenticated and `HTTP 404` authenticated.
- **Ex 5.6:** Deleting a card's worktree after push shows an unavailable-worktree notice with **`Dismiss`** while other cards and **Essence Progress** work normally.

### D6: Blocking Waiter Lifecycle (`push --wait` & `wait`)

Short-lived commands (`lens card push` without `--wait`, `lens deck`, `lens <path>`, `lens review`) stay within the `10s` acknowledgment bound. Opt-in waiters (`lens card push --kind review ... --wait [--timeout <SECONDS>]` and `lens card wait <card-id> [--revision <N>] [--timeout <SECONDS>]`) block until a terminal/waiter outcome occurs.

- **Shared pre-checks (`wait` & `push --wait`):**
  1. Invalid `--timeout` (`0`, negative, non-integer) or invalid `--revision` (`0`, non-integer) must exit non-zero on `stderr` with empty `stdout`.
  2. `--kind progress` on `push --wait`, or any `progress:*` ID on `wait` (even if absent or gateway stopped), must return `{"schema_version":1,"status":"not_waitable"}` immediately (non-zero, zero wait, zero state mutation).
- **`push --kind review ... --wait`:** After Steps 1–2, executes full `D3` validation, running-gateway and matching deck state-directory checks (`D8`, failing loudly on `stderr` when stopped or mismatched), terminal-ID rejection, and card creation/supersede, then blocks on the created or bumped revision until outcome, timeout, or `lens stop`.
- **Evaluation precedence (`wait <card-id>`):** After Steps 1–2:
  3. Look up `<card-id>` in persisted state (missing → non-zero on `stderr`, empty `stdout`).
  4. If `--revision <N>` is supplied and `N > card.revision`, exit non-zero on `stderr` with empty `stdout`.
  5. If `--revision <N>` is supplied and `N < card.revision`, return `superseded` immediately (non-zero, `"revision": N`, `"resolved_at": card.updated_at`), taking precedence over later terminal states or a stopped gateway.
  6. If the card is already terminal (`completed` / `dismissed`), return that outcome immediately.
  7. If the gateway is stopped, return `service_stopped` immediately (non-zero); otherwise verify matching deck state directory (`D8`) and block until outcome, timeout, or `lens stop`.
- Waiter outputs on `stdout`:
  - `completed` (exit `0`; `completed_at` serializes `card.resolved_at`, and `review_export` uses the default `R7` `resolved`-excluded view): `{"schema_version":1,"card_id":"...","revision":N,"outcome":"completed","completed_at":"...","review_export":{...}}`
  - `dismissed` (non-zero; `resolved_at` serializes `card.resolved_at`): `{"schema_version":1,"card_id":"...","revision":N,"outcome":"dismissed","resolved_at":"..."}`
  - `superseded` (non-zero; `N` is the waited/superseded revision and `resolved_at` is the card's `updated_at`): `{"schema_version":1,"card_id":"...","revision":N,"outcome":"superseded","resolved_at":"..."}`
  - `timeout` (non-zero; card stays `waiting`): `{"schema_version":1,"card_id":"...","revision":N,"status":"timeout"}`
  - `service_stopped` (non-zero; card stays `waiting`; unblocks within `1000ms` on `lens stop`): `{"schema_version":1,"card_id":"...","revision":N,"status":"service_stopped"}`

- **Ex 6.1:** `push --kind review --wait` exits `0` with `outcome: "completed"` and `review_export` when **Complete Review** is clicked.
- **Ex 6.2:** Calling `wait <id>` after completion returns immediately with exit `0`; calling `wait <id> --revision 1` after supersede (even if revision 2 later completed or the gateway stopped) returns immediately non-zero with `"revision":1,"outcome":"superseded"`.
- **Ex 6.3:** **Dismiss** exits non-zero with `"dismissed"`; **Defer** moves the card to the back of **Waiting for You** without unblocking the waiter; active re-push exits the old waiter non-zero with `"superseded"`.
- **Ex 6.4:** `--timeout 2` exits non-zero with `"status":"timeout"` leaving the card `waiting`.
- **Ex 6.5:** `lens stop` unblocks active waiters within `1000ms` with `"status":"service_stopped"`; invoking `wait <waiting-id>` while stopped returns `"status":"service_stopped"` immediately; after restart, `wait <id>` resumes.
- **Ex 6.6 (fail):** `push --kind progress --file snap.json --wait` (even while stopped) and `wait progress:lens:deck` (or `wait progress:missing:card`) exit non-zero immediately with `{"schema_version":1,"status":"not_waitable"}` and zero mutation; `push --kind review --title "Check" --wait` while stopped or targeting a terminal `--id`, `--timeout 0`, `--timeout abc`, `--revision 99`, or `wait no-such-id` exits non-zero on `stderr` with empty `stdout`.

### D7: Live Deck SSE & Multi-Device Sync

Authenticated `GET /deck/events` must stream Server-Sent Events (`card_pushed`, `card_updated` on in-place revision bump or `Defer` queue reordering, `card_resolved`, `progress_updated`, and `resync` on lag/reconnect) with periodic keepalives and `Cache-Control: no-store`.

- All card and progress mutations must update connected paired devices live without manual reload and without clobbering open unsaved draft editors inside `/cards/<id>/...`.
- Brief disconnects or host sleep must keep the visible deck usable and reconcile missed updates on reconnect without reload loops.

- **Ex 7.1:** Pushing a `review` card updates both paired phone and desktop live; completing it on phone removes it live on desktop while leaving an open draft editor on another card intact.
- **Ex 7.2 (resilience):** Dropping and restoring SSE reconciles missed card/progress changes cleanly via `resync` without reload loops.
- **Ex 7.3 (fail):** Unauthenticated `GET /deck/events` returns `HTTP 401`; revoking a paired device immediately terminates its active SSE stream (`D2`).

### D8: Zero Repo Pollution, Owner-Private Persistence & Shutdown Drain

Lens must never write inside any target worktree or `.git/`.

- Deck state (cards, progress snapshots, `last_pairing_origin`, and salted device session hashes) must live in an owner-private directory (`0700` dir, `0600` files) resolved strictly in order: (1) `$LENS_STATE_DIR/deck`, (2) `$XDG_STATE_HOME/lens/deck`, (3) `$HOME/.local/state/lens/deck`.
- Any resolved deck state path whose canonical location (or nearest existing ancestor) equals or lies inside **any** Git worktree or `.git` common directory must fail loudly on `stderr` with zero fallback.
- Every gateway-bound command (`lens deck`, `lens deck pair`, `lens deck status` when running, `lens deck revoke` when running, `lens card push`, and blocking `lens card wait`) must validate its resolved deck state directory against this rule and, if a deck gateway is already running against a *different* canonical deck state directory, must fail loudly on `stderr` naming the mismatch and instructing `lens stop` rather than reusing the mismatched gateway.
- Unwritable, unsecurable, or corrupt JSON state must fail loudly without truncating persisted files.
- Device sessions, cards, and progress snapshots must survive `lens stop` and restart; in-memory pairing codes clear on `lens stop`. `lens stop` must close `/deck/events` and `/cards/<id>/...` SSE streams, unblock waiters (`service_stopped`), and finish atomic writes concurrently within `1000ms`.

- **Ex 8.1:** Full pair, push, review, complete, and export flow leaves every target worktree's `git status` and `.git/` untouched.
- **Ex 8.2:** `lens stop` then `lens deck` preserves paired cookies, cards, and progress snapshots (active unexchanged pairing codes are invalidated).
- **Ex 8.3 (fail):** `LENS_STATE_DIR` inside any Git worktree, read-only, pointing at corrupt JSON, or mismatched against a running gateway's active deck state directory exits non-zero on `stderr` with zero repo writes and zero truncation.
- **Ex 8.4:** With open SSE and active `lens card wait`, `lens stop` completes within `1000ms` unblocking the waiter with `service_stopped`.

## 3. Black-Box Card State Lifecycle

```mermaid
stateDiagram-v2
    [*] --> waiting: push --kind review
    waiting --> waiting: re-push same --id (new revision, old waiter superseded)
    waiting --> waiting: Defer (move to back of Waiting for You, waiter keeps waiting)
    waiting --> completed: Complete Review (publish drafts or 0-comment approval)
    waiting --> dismissed: Dismiss (drafts stay unpublished)
    completed --> [*]
    dismissed --> [*]
```

## 4. System Sequence Diagrams

### SSD-DK-1: Pair Device & Open Installed PWA

```mermaid
sequenceDiagram
    actor Human
    participant CLI as lens CLI
    participant Deck as Lens Deck Gateway
    participant Browser as Phone / Desktop PWA

    Human->>CLI: lens deck pair --origin https://host.ts.net --label phone
    CLI->>Deck: Create single-use pairing code (300s TTL)
    Deck-->>CLI: Return code and /pair URL
    Human->>Browser: GET /pair?code=code (does not consume code)
    Human->>Browser: Submit pairing form
    Browser->>Deck: POST /pair with code
    Deck-->>Browser: Consume code, set HttpOnly Secure SameSite=Strict cookie, redirect to /
    Browser->>Deck: GET /manifest.webmanifest, /sw.js, /, and /deck/events
    Deck-->>Browser: Return PWA shell, cards, progress snapshots, SSE stream
```

### SSD-DK-2: Push Review Card (`--wait`), Complete Review & Return Export

```mermaid
sequenceDiagram
    actor Agent
    participant CLI as lens card CLI
    participant Deck as Lens Deck Gateway
    participant Browser as Phone / Desktop PWA

    Agent->>CLI: lens card push --kind review --title Review-spec --wait
    CLI->>Deck: Validate worktree and base, persist waiting card, subscribe waiter
    Deck-->>Browser: SSE card_pushed
    Browser->>Deck: Open /cards/id/ (cookie auth)
    Deck-->>Browser: Serve isolated review workbench for card worktree
    Browser->>Deck: Click Complete Review with revision and snapshot_id
    Deck->>Deck: Publish remaining drafts and transition waiting to completed
    Deck-->>Browser: SSE card_resolved
    Deck-->>CLI: Unblock waiter (completed and review_export JSON)
    CLI-->>Agent: Exit 0 with deterministic JSON on stdout
```

### SSD-DK-3: Push Essence Progress & Multi-Device Sync

```mermaid
sequenceDiagram
    actor Agent
    participant CLI as lens card CLI
    participant Deck as Lens Deck Gateway
    participant Phone as Phone PWA
    participant Desktop as Desktop Browser

    Agent->>CLI: lens card push --kind progress --file progress.json
    CLI->>Deck: Validate strict 3-alpha schema, upsert progress card
    Deck-->>CLI: Exit 0
    Deck-->>Phone: SSE progress_updated
    Deck-->>Desktop: SSE progress_updated
    Note over Phone,Desktop: Waiting for You count remains unchanged
```

## 5. External Operation Contracts

| ID | Operation | Preconditions | Postconditions | Failures |
|---|---|---|---|---|
| `OC-DK-1` | `start_deck_gateway(port?)` | Valid port; writable state dir (`D8`); no conflict (`D1`). | Binds `127.0.0.1:<port>` (or reuses identical gateway); prints URL and `tailscale serve` hint. | Per `D1`, `D8`. |
| `OC-DK-2` | `create_pairing_code(origin?, label?)` & `exchange_pairing_code(code)` | Running gateway; valid bare origin; unused unexpired code (`D2`). | Issues `300s` code; `POST /pair` consumes code, stores salted hash, sets `Secure` cookie. | Per `D2`, `D8`. |
| `OC-DK-3` | `list_devices()` & `revoke_device(device_id \| all)` | Readable state dir; known ID if not `--all` (`D2`). | Lists devices without secrets; revocation invalidates cookie and closes live SSE streams. | Per `D2`, `D8`. |
| `OC-DK-4` | `push_card(kind, payload, id?, wait?, timeout?)` | Running gateway (except `progress --wait`); closed kind; `<= 65,536` B; valid worktree/base or strict 3-alpha JSON; `--wait` only on `review` (`D3`, `D6`). | Persists `waiting` `review` card (superseding matching `waiting` ID) or upserts `progress`; blocks if `--wait`. | Per `D3`, `D6`, `D8`. |
| `OC-DK-5` | `wait_card(card_id, revision?, timeout?)` | Existing `review` card ID; positive `--revision`/`--timeout` if set (`D6`). | Applies `D6` precedence; returns immediately or blocks until outcome/timeout/`service_stopped`. | Per `D6`, `D8`. |
| `OC-DK-6` | `list_cards(kind?, status?)` & `export_card(card_id, format?, include_resolved?)` | Readable state; mutually exclusive format flags (`D3`). | Offline deterministic listing or card outcome + `published` comments only. | Per `D3`, `D8`. |
| `OC-DK-7` | `resolve_card(cookie, card_id, action, revision, snapshot_id?)` | Valid cookie (`D2`); `waiting` `review` card; matching `revision`; `snapshot_id` required for `complete` (`D5`). | `complete` sets `resolved_at`/`updated_at`, publishes drafts (or 0-comment approval), freezes full `published` snapshot, broadcasts `card_resolved`, and emits default `review_export` to waiters; `defer` updates `queue_at`/`updated_at`, keeps `waiting`, drafts, and waiters intact, and broadcasts `card_updated`; `dismiss` sets `resolved_at`/`updated_at`, keeps drafts unpublished, broadcasts `card_resolved`, and unblocks waiters with `dismissed`. | Per `D2`, `D5`, `D8`. |
| `OC-DK-8` | `stream_deck_events(cookie)` | Valid cookie (`D2`). | Streams `card_pushed`, `card_updated`, `card_resolved`, `progress_updated`, `resync`; closes on revoke or `1000ms` stop. | Per `D2`, `D8`. |
