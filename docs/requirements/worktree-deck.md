---
type: "Feature Specification"
title: "Agent-Pushed Card Inbox, Essence Progress Deck, and Mobile PWA Requirements"
description: "Prescriptive black-box requirements, actors, card lifecycle, system sequence diagrams, and external CLI/JSON contracts for lens deck, device pairing, lens card with blocking waiters, Waiting for You and Essence Progress PWA views, and isolated per-card review completion."
id: "REQ-WORKTREE-DECK"
status: "accepted"
tags: [requirements, specification, worktree-deck, cards, essence, pwa, pairing]
generated: { by: "agent/thinker", at: "2026-12-28T19:20:00+08:00" }
verified: { by: "human:sirius", at: "2026-12-29T00:50:26+08:00" }
---

# Agent-Pushed Card Inbox, Essence Progress Deck, and Mobile PWA Requirements

Provenance: [`PROP-AGENT-PUSHED-CARD-INBOX`](../proposals/agent-pushed-card-inbox-and-mobile-pwa.md) · [`REQ-REVIEW-WORKBENCH`](review-workbench.md) · [`VISION`](../../VISION.md) · [`glossary.md`](../glossary.md)

## 1. Purpose, Scope, Actors & Journey

`lens deck` provides a human-pulled (zero push notifications) inbox of agent-pushed cards over a single-port loopback gateway (`127.0.0.1:<port>`), reached privately over `HTTPS` (or directly on loopback for local checks in localhost-secure-context browsers such as Chromium or Firefox; macOS Safari and remote devices require `HTTPS`). It serves an installable Progressive Web App (`PWA`) with **Waiting for You** (actionable cards) and **Essence Progress** (status-only 3-alpha snapshots), storing all state outside target Git repositories with owner-only `0700`/`0600` permissions. Coding agents push artifacts exclusively through the `lens card` CLI without agent-specific API coupling or human working-tree management. Standalone `lens <path>` and `lens review` remain unchanged.

### Actors

- **Reviewer (Human):** Starts and stops the deck gateway, pairs and revokes devices, opens the deck on their own schedule via phone or desktop, inspects **Essence Progress** and rendered review cards, writes comments, and chooses **Complete Review**, **Defer**, or **Dismiss**.
- **Coding Agent:** Pushes `review` cards and `progress` snapshots through `lens card push`, optionally waits on a `review` card revision (`--wait` / `lens card wait`), and reads exported review comments through `lens card export`.
- *(Supporting external infrastructure, not an actor)*: **Tailscale (`tailscale serve`)** — optional private `HTTPS` reverse proxy configured by the Reviewer so a phone can reach the loopback gateway over the tailnet.

Shared domain vocabulary (**Deck gateway**, **Waiting for You**, **Essence Progress**, **Actionable card**, **Progress snapshot**, **Pairing code**, **Paired device session**, **Bare origin**, **Waiter**, **Terminal outcome**, **Pull-based inbox**, and **Owner-private external state**) is defined in [`docs/glossary.md`](../glossary.md).

### System Boundary

```mermaid
flowchart LR
    Agent["Coding Agent (CLI)"] -->|"lens card push / wait / list / export / remove"| CLI["lens CLI"]
    Reviewer["Reviewer (Human)"] -->|"lens deck / pair / devices / revoke"| CLI
    CLI <-->|"local IPC"| Daemon["Per-User Lens Service"]
    Daemon <--> Store["Owner-Private External State"]
    Daemon <-->|"loopback proxy"| TS["tailscale serve (HTTPS in tailnet)"]
    TS <-->|"HTTPS + paired device session"| PWA["Phone PWA / Desktop Browser"]
    Reviewer <-->|"opens, reviews, resolves"| PWA
```

### Non-Goals

- No push notifications, permission prompts, badges, webhooks, `ntfy`, shell hooks, or push relays.
- No native Android APK, GitHub PR sync, CI polling, background `git fetch`, or hosted review submission.
- No directory crawling, repository registry, side-by-side diffs, or writes inside any target repository or `.git/`.
- No agent-authored HTML/JS frames, cloud hosting, cross-machine repo syncing, multi-host switcher, or public `tailscale funnel`.
- No interactive decision cards (such as scope or blast-radius selectors, outside the closed `{review, progress}` set in `R-DK-3`), chat UI, editor, terminal, or agent runner.

### Happy-Path Journey

1. Reviewer runs `lens deck` and exposes `http://127.0.0.1:<port>` privately through `tailscale serve`.
2. Reviewer runs `lens deck pair --origin https://host.ts.net --label phone`, completes pairing in the browser, receives a persistent paired device session, and installs the PWA.
3. Coding Agent runs `lens card push --kind review --title Review-auth --wait` (and optionally pushes a `progress` snapshot separately).
4. Phone and desktop update live: **Waiting for You** shows the `review` card; **Essence Progress** shows the 3-alpha snapshot.
5. Reviewer opens the card, inspects rendered specs/diagrams/single-column diffs, adds comments (or none), and clicks **Complete Review**.
6. Lens publishes remaining drafts for that card's `(worktree, branch)`, retires the card live, and unblocks the waiter with exit `0` and JSON export.

### Stopped-Gateway CLI Matrix

| Command | Behavior When Deck Gateway Is Stopped |
|---|---|
| `lens deck` | Starts or reuses per-user service and binds gateway (`R-DK-1`). |
| `lens deck status [--json]` | Never auto-starts; prints stopped state (with offline counts if readable) and exits non-zero (`R-DK-1`). |
| `lens deck pair` | Never auto-starts; exits non-zero on `stderr` instructing `lens deck` (`R-DK-2`). |
| `lens deck devices [--json]` | Offline-capable; reads persisted state without starting service (`R-DK-2`). |
| `lens deck revoke` | Offline-capable; updates persisted store directly (`R-DK-2`). |
| `lens card push` | Fails closed on `stderr` instructing `lens deck` (`progress --wait` returns `not_waitable` first) (`R-DK-3`, `R-DK-6`). |
| `lens card wait` | Applies `R-DK-6` precedence (returns `not_waitable`, `superseded`, or terminal outcome immediately; else exits non-zero with `service_stopped`). |
| `lens card list` / `export` | Offline-capable; reads persisted state without starting service (`R-DK-3`). |
| `lens card remove <progress-id> [--json]` | Offline-capable; updates persisted store directly (syncs live when running) (`R-DK-3`, `R-DK-8`). |

## 2. System Sequence Diagrams

### SSD-1: Pair Device & Open Installed PWA

```mermaid
sequenceDiagram
    actor Reviewer
    participant CLI as lens CLI
    participant Deck as Lens Deck Gateway
    participant App as Phone / Desktop PWA

    Reviewer->>CLI: lens deck pair --origin https://host.ts.net --label phone
    CLI->>Deck: Create single-use pairing code (300s TTL)
    Deck-->>CLI: Return code and pairing link
    Reviewer->>App: Open pairing link (does not consume code)
    Reviewer->>App: Submit pairing form
    App->>Deck: Submit pairing code
    Deck-->>App: Consume code, issue paired device session, open deck home
    App->>Deck: Load PWA shell, cards, progress snapshots, live updates
    Deck-->>App: Return shell, cards, progress snapshots, live stream
```

### SSD-2: Push Review Card (`--wait`), Complete Review & Return Export

```mermaid
sequenceDiagram
    actor Agent as Coding Agent
    participant CLI as lens card CLI
    participant Deck as Lens Deck Gateway
    participant App as Phone / Desktop PWA
    actor Reviewer

    Agent->>CLI: lens card push --kind review --title Review-spec --wait
    CLI->>Deck: OC-1 push_card (validate worktree and base, persist waiting card, subscribe waiter)
    Deck-->>App: Live card arrival update
    Reviewer->>App: Open review card
    App->>Deck: Load isolated review workbench for card worktree
    Deck-->>App: Serve rendered specs, diagrams, and single-column diffs
    Reviewer->>App: Click Complete Review
    App->>Deck: OC-2 resolve_card (complete with revision and snapshot_id)
    Deck->>Deck: Publish remaining drafts and transition waiting to completed
    Deck-->>App: Live card resolved update
    Deck-->>CLI: Unblock waiter (completed and review_export JSON)
    CLI-->>Agent: Exit 0 with deterministic JSON on stdout
```

### SSD-3: Push Essence Progress & Multi-Device Sync

```mermaid
sequenceDiagram
    actor Agent as Coding Agent
    participant CLI as lens card CLI
    participant Deck as Lens Deck Gateway
    participant Phone as Phone PWA
    participant Desktop as Desktop Browser
    actor Reviewer

    Agent->>CLI: lens card push --kind progress --file progress.json
    CLI->>Deck: OC-1 push_card (validate strict 3-alpha schema, upsert progress card)
    Deck-->>CLI: Exit 0
    Deck-->>Phone: Live progress update
    Deck-->>Desktop: Live progress update
    Reviewer->>Phone: Inspect Essence Progress tab
    Note over Phone,Desktop: Waiting for You count remains unchanged
```

## 3. Selective Operation Contracts

Only the two multi-entity atomic SSD operations carry explicit contracts below; single-entity CLI and management commands (`R-DK-1`–`R-DK-4`, `R-DK-6`, `R-DK-7`) are governed directly by their rules and acceptance examples.

| ID | Operation | Source / SSD | Preconditions | Postconditions | Failures |
|---|---|---|---|---|---|
| `OC-1` | `push_card(kind, payload, id?, wait?, timeout?)` | `SSD-2`, `SSD-3` (`R-DK-3`, `R-DK-6`) | Running gateway (except `progress --wait`); closed kind; `<= 65,536` B (`progress` JSON or compact `review` metadata JSON); valid worktree/base or strict 3-alpha JSON; no second `waiting` card for same `(worktree, branch)`; `--wait` only on `review` (`R-DK-3`, `R-DK-6`). | Persists `waiting` `review` card (in-place `--id` replace resets omitted optional fields to `null`) or upserts `progress`; blocks if `--wait`. | Per `R-DK-3`, `R-DK-6`, `R-DK-8`. |
| `OC-2` | `resolve_card(session, card_id, action, revision, snapshot_id?)` | `SSD-2` (`R-DK-5`, `R-DK-6`) | Valid paired session (`R-DK-2`); `waiting` `review` card; matching `revision`; `snapshot_id` required for `complete` (`R-DK-5`). | `complete` sets `resolved_at`/`updated_at`, publishes drafts (or 0-comment approval), freezes full `published` snapshot, notifies devices live, and emits default `review_export` to waiters; `defer` updates `queue_at`/`updated_at`, keeps `waiting`, drafts, and waiters intact, and notifies devices to reorder; `dismiss` sets `resolved_at`/`updated_at`, keeps drafts unpublished, notifies devices live, and unblocks waiters with `dismissed`. | Per `R-DK-2`, `R-DK-5`, `R-DK-8`. |

## 4. Prescriptive Rules & Example Mapping

### R-DK-1: Dedicated Single-Port Deck Gateway (`lens deck`)

`lens deck [--port <PORT>]` must resolve the port in order: (1) `--port <PORT>`, (2) `LENS_DECK_PORT`, (3) `4193`. Invalid ports (`0`, `> 65535`, non-numeric) must exit non-zero on `stderr` without binding. It must bind exclusively on `127.0.0.1:<port>`, leave standalone `lens <path>` and `lens review` sessions untouched, and print `http://127.0.0.1:<port>` plus a `tailscale serve --bg http://127.0.0.1:<port>` hint to `stdout` without invoking `tailscale`.

- When the gateway is already running and neither `--port` nor `LENS_DECK_PORT` is set—or the resolved port equals the active port—`lens deck` must validate both resolved state directories (`R-DK-8`: deck state dir and canonical review store dir) and verify both match the running gateway before reusing it idempotently and exiting `0`.
- When the gateway is already running and an explicit `--port` or `LENS_DECK_PORT` resolves to a *different* port—or either resolved state directory differs from the running gateway—`lens deck` must fail loudly on `stderr` naming the mismatch and instructing `lens stop`—never silently ignoring the port or state directory or stopping active sessions.
- Port bind conflicts with another process must exit non-zero on `stderr` naming the port.
- `lens deck status [--json]` must report `running`, `url`, `port`, `paired_device_count`, `waiting_card_count`, and `progress_initiative_count`. `--json` must emit `{"schema_version":1,"running":bool,"url":"...|null","port":N|null,"paired_device_count":N,"waiting_card_count":N,"progress_initiative_count":N}` (reading persisted counts offline when stopped and readable, else `0` only if store does not yet exist; failing loudly on corrupt state). Exit `0` when running, non-zero when stopped.
- `deck` and `card` as the first positional arg must select those subcommands; `./deck` and `./card` must target literal paths.

- **Ex 1.1:** Default `lens deck` binds `127.0.0.1:4193`, prints URL and `tailscale serve --bg http://127.0.0.1:4193`, and leaves active `lens review` intact.
- **Ex 1.2:** `LENS_DECK_PORT=4200 lens deck` binds `4200`; `--port 4205` overrides `LENS_DECK_PORT`.
- **Ex 1.3 (fail):** While running on `4193` with state directory `A`, `lens deck --port 4200`, `LENS_DECK_PORT=4200 lens deck`, `LENS_STATE_DIR=B lens deck`, and `LENS_STATE_DIR=/repo/wt lens deck` all exit non-zero on `stderr` naming the conflict and suggesting `lens stop` (or rejecting the inside-repo path).
- **Ex 1.4 (fail):** `--port 0`, `--port 70000`, `--port abc`, or a port held by another process exits non-zero on `stderr`.
- **Ex 1.5:** `lens ./deck` and `lens ./card` open literal paths; `lens deck status --json` exits `0` (`"running":true`) when running and non-zero (`"running":false`) when stopped.

### R-DK-2: One-Time Device Pairing, Session Auth & Fail-Closed Access

```plantuml
@startuml
hide empty description

state "Pairing Code (one-time, 300s TTL)" as Code {
  state "Active (Unused)" as code_active
  [*] --> code_active : lens deck pair
  code_active --> code_active : open pairing link\n(does not consume)
  code_active --> consumed : submit valid code\n(creates paired session;\nreplay denied)
  code_active --> expired : 300s TTL elapsed\n(submit denied)
  code_active --> cleared : lens stop\n(invalidated)
  consumed --> [*]
  expired --> [*]
  cleared --> [*]
}

state "Paired Device Session" as Session {
  state "Active (Paired)" as session_active
  [*] --> session_active : code consumed
  session_active --> session_active : lens stop / restart\n(persists across restart)
  session_active --> revoked : lens deck revoke\n(closes live stream immediately;\nrequests denied)
  revoked --> [*]
}
@enduml
```

`lens deck pair [--origin <ORIGIN>] [--label <LABEL>]` must require a running gateway, generate a single-use pairing code (`>= 128` bits of entropy, `300s` TTL, invalidated on `lens stop`), print the manual code to `stdout`, and—when `--origin` is supplied or a prior bare pairing origin is persisted—print a pairing link built from that bare origin. `--origin` must be a bare origin (`https://` for cross-browser parity including macOS Safari and remote phones, or loopback `http://127.0.0.1[:port]` / `http://localhost[:port]` for local checks in Chromium/Firefox; no path beyond optional `/`, no query, no fragment, no userinfo). Invalid origins or stopped gateways must exit non-zero on `stderr` without creating a code.

- Viewing the pairing page (even when opening a link containing the code) must **not** consume the code. Only explicit pairing submission may atomically consume a valid, unexpired code, create an independent paired device session (never persisting raw session credentials), persist `last_pairing_origin` (when `--origin` was used), issue a secure session credential without leaving secrets in URLs, history, or bookmarks, and redirect cleanly to the deck home view.
- Expired, malformed, unknown, or replayed pairing codes must be denied without issuing a session. Repeated failed pairing attempts must be rate-limited without revealing code validity.
- `lens deck devices [--json]` must list devices ordered by `paired_at` asc, `id` asc without secrets (`{"schema_version":1,"devices":[{"id":"...","label":"...","paired_at":"...","last_seen_at":"..."}]}`). Default `label` is `"unnamed-device"`; `last_seen_at` initializes to `paired_at` and updates on authenticated activity (throttled at most once per `60s`).
- `lens deck revoke <device-id>` and `lens deck revoke --all` must invalidate matching sessions immediately, denying subsequent requests **and immediately closing already-open live update streams** held by those sessions. Unknown `<device-id>` must exit non-zero on `stderr`.
- **Fail-closed boundary:** Every deck interaction and live update stream (excluding unauthenticated app-install metadata, bundled icons, offline fallback page, and pairing entry) must verify a valid paired device session and fail closed before inspecting cards, snapshots, worktrees, or store. Lens must never authenticate via reverse-proxy identity headers alone, must never embed session secrets in URLs, bookmarks, or install metadata, and must disallow external CDNs and inline script execution.

- **Ex 2.1:** Pairing `phone` and `laptop` creates two independent sessions active simultaneously; opening the pairing link before submitting does not consume the code.
- **Ex 2.2 (fail):** Replaying a consumed code or submitting a code older than `300s` is rejected with no session created.
- **Ex 2.3:** `lens deck revoke <phone-id>` immediately closes the phone's open live update stream and rejects its next request while `laptop` stays authorized.
- **Ex 2.4 (fail):** Requesting cards or live updates without a valid paired session (even when sending reverse-proxy identity headers) is rejected before inspecting state.
- **Ex 2.5 (fail):** `--origin http://100.64.0.10:4193`, `--origin https://host.ts.net/extra?x=1`, `--origin ftp://host`, or `lens deck pair` while stopped exits non-zero on `stderr`.
- **Ex 2.6 (fail):** Repeated invalid pairing submissions are rate-limited without leaking code validity; `lens deck revoke no-such-id` exits non-zero on `stderr`.

### R-DK-3: Agent-Pushed Card CLI (`lens card`) & Closed Kinds

`lens card` must expose `push`, `wait`, `list`, `export`, and `remove`.

- **Closed kinds & running gateway:** `push` must accept `--kind review` or `--kind progress` only; missing, unknown, or unsupported kinds (including `decision`) must fail closed on `stderr` with zero mutation. Except where `R-DK-6` Step 2 returns `not_waitable` immediately for `--kind progress --wait` (after `R-DK-6` Step 1 validates `--timeout`/`--revision`), pushing cross-kind flags (`--payload`/`--file` with `--kind review`; `--title`/`--base`/`--id`/`--project`/`--initiative`/`--summary`/positional `PATH` with `--kind progress`), missing/conflicting payload flags, or pushing while the deck gateway is stopped must fail closed on `stderr` with empty `stdout`.
- **Payload bound:** Both `progress` JSON inputs (`--payload <json|->` or `--file <path>`, mutually exclusive) and the compact UTF-8 JSON encoding of `review` push metadata `{"title":...,"project":...,"initiative":...,"summary":...}` (with omitted optional fields encoded as `null`) must not exceed `65,536` bytes (`64 KiB`). Larger inputs must fail closed on `stderr` with an explicit size error and zero silent truncation.
- **Card identifier grammar:** Valid `--id`, `project_id`, and `initiative_id` values must match `^[A-Za-z0-9][A-Za-z0-9._-]*$` with no `..` substring (rejecting `.`, `..`, leading dots, `:`, whitespace, and path separators).
- **`review` push:** `lens card push --kind review --title <TITLE> [PATH] [--base <REF>] [--id <CARD-ID>] [--project <PROJECT>] [--initiative <INITIATIVE>] [--summary <TEXT>] [--wait [--timeout <SECONDS>]] [--json]` must validate `PATH` (default: cwd) as a non-bare Git worktree with resolvable `base` (`REQ-REVIEW-WORKBENCH` `R1`/`R2`), require non-empty trimmed `title`, and pin the active branch context. `--json` is always the boolean JSON output-format flag across all `lens card` and `lens deck` commands (without `--wait`, non-`--json` prints `<card-id>`; `--json` emits `{"schema_version":1,"card":{...}}`).
  - Omitting `--id` assigns a unique card ID (`status: "waiting"`, `revision: 1`, `queue_at: created_at`, `resolved_at: null`).
  - Explicit `--id` matching a `waiting` `review` card for the **same** `(worktree, branch, base)` must replace it in place (`revision + 1`, keeping `id`, `created_at`, and `queue_at` fixed, updating `updated_at`, setting omitted optional flags `--project`/`--initiative`/`--summary` to `null`) and unblock any prior waiter with `superseded`. Changing `worktree`, `branch`, or `base` on an existing `--id`, matching a terminal card (`completed`, `dismissed`), or matching a `progress:...` ID must fail closed on `stderr` with zero mutation.
  - Any `review` push (whether `--id` is omitted or specifies a different ID) while another `waiting` `review` card already targets the exact same `(worktree, branch)` must fail closed on `stderr` naming the existing card ID (suggesting `--id <existing-id>` to supersede).
- **`progress` push:** `lens card push --kind progress (--payload <json|-> | --file <path>) [--json]` must enforce a strict JSON schema rejecting unknown keys at **every** nesting level (top-level, `alphas`, alpha object, item object): valid `project_id` and `initiative_id`, non-empty trimmed `project_title` and `initiative_title`, and exact 3-key `alphas` (`requirements`, `software_system`, `work`) where each alpha has non-empty trimmed `state` and `items: [{ label: non-empty trimmed string, status: "done" | "in_progress" | "pending" }]`. Canonical ID is `progress:<project_id>:<initiative_id>`. Upserts preserve `created_at` and advance `updated_at` without touching **Waiting for You**.
- **Card JSON schemas:**
  - `review`: `{"id":"...","kind":"review","title":"...","project":"...|null","initiative":"...|null","summary":"...|null","worktree":"...","base":"...","branch":"...","status":"waiting|completed|dismissed","revision":N,"created_at":"...","queue_at":"...","updated_at":"...","resolved_at":"...|null"}` (RFC 3339 UTC timestamps).
  - `progress`: `{"id":"progress:<p>:<i>","kind":"progress","project_id":"...","initiative_id":"...","project_title":"...","initiative_title":"...","alphas":{"requirements":{"state":"...","items":[{"label":"...","status":"done|in_progress|pending"}]},"software_system":{...},"work":{...}},"created_at":"...","updated_at":"..."}`.
- **Offline `list` & `export`:**
  - `lens card list [--kind review|progress] [--status waiting|completed|dismissed] [--json]` runs offline (zero daemon startup). `--status` with `--kind progress` must fail closed on `stderr`; `--status` without `--kind` filters to `review` cards with that status. `--json` emits `{"schema_version":1,"cards":[{...}]}`. `--kind progress` orders by `updated_at` desc, `project_id` asc, `initiative_id` asc; all other listings order by `queue_at` asc, `id` asc (using `created_at` for `progress` cards in mixed listings).
  - `lens card export <card-id> [--json | --markdown] [--include-resolved]` runs offline with mutually exclusive format flags (default: `--markdown`). For `review` cards, JSON emits `{"schema_version":1,"kind":"review","card":{...},"review_export":{...}}` reusing `REQ-REVIEW-WORKBENCH` `R7` schema v1: `completed` cards filter from their immutable persisted `published` comment snapshot (`resolved` excluded unless `--include-resolved` is set, never drifting from later cards); `waiting`/`dismissed` cards read `published` comments from the canonical review store (`$LENS_STATE_DIR` → `$XDG_STATE_HOME/lens/review` → `$HOME/.local/state/lens/review`; `draft` comments are **never** emitted). For `progress` cards, JSON emits `{"schema_version":1,"kind":"progress","card":{...}}` and `--include-resolved` must exit non-zero on `stderr`. Unknown `<card-id>`, conflicting flags, or corrupt state must exit non-zero on `stderr` with empty `stdout`.
- **Offline/live `remove` (`progress` snapshots only):** `lens card remove <progress-id> [--json]` must validate the state directory (`R-DK-8`), remove the matching `progress` snapshot from persisted state (directly offline when stopped; via the running gateway with live multi-device sync and `R-DK-8` dual state-directory match when running), and must never silently auto-delete snapshots. Passing an unknown ID, malformed ID, or a `review` card ID must fail closed on `stderr` with empty `stdout` and zero mutation (`review` cards retire via **Complete Review** or **Dismiss**). Non-`--json` prints `<progress-id>`; `--json` emits `{"schema_version":1,"removed_id":"progress:<p>:<i>"}`. Re-pushing the same `(project_id, initiative_id)` later creates a fresh snapshot cleanly.

- **Ex 3.1:** Pushing `--kind review --title "Review auth" --json` creates a `waiting` card (`revision: 1`) and prints `{"schema_version":1,"card":{...}}` with `id`, `revision`, and `status`.
- **Ex 3.2:** Re-pushing `--id auth-spec` (omitting `--summary` previously set to `"old"`) while `waiting` on the same `(worktree, branch, base)` sets `revision: 2`, resets `summary` to `null`, and unblocks the `revision: 1` waiter with `superseded`.
- **Ex 3.3 (fail):** Re-pushing a `completed` `--id`, changing `worktree`/`branch`/`base` on an existing `--id`, pushing with omitted or different `--id` when a `waiting` card already exists for the same `(worktree, branch)`, supplying `--id .` / `--id ../bad` / `--id a:b`, passing cross-kind flags, or pushing while the gateway is stopped exits non-zero on `stderr` with zero mutation.
- **Ex 3.4:** Pushing a valid `progress` snapshot twice upserts `progress:<project_id>:<initiative_id>`, preserving `created_at` and leaving **Waiting for You** unchanged.
- **Ex 3.5 (fail):** `--kind decision`, `--kind unknown`, extra top-level/alpha/item keys, invalid item status `"blocked"`, or malformed JSON exits non-zero on `stderr` keeping the prior snapshot intact.
- **Ex 3.6 (fail):** A `70,000`-byte `--payload`/`--file` input or `review` metadata payload exits non-zero on `stderr` naming the `65,536`-byte limit without truncating or persisting.
- **Ex 3.7:** After `lens stop`, `lens card export <review-id> --json` emits `published` comments only (never `draft`, excluding `resolved` unless `--include-resolved`); completing a card freezes its `published` comments for both default and `--include-resolved` exports. `--json --markdown`, `--kind progress --status waiting`, or `--include-resolved` on a `progress` card exits non-zero on `stderr` with empty `stdout`.
- **Ex 3.8:** Running `lens card remove progress:lens:deck` (while running or offline after `lens stop`) drops it from `lens card list`, `lens deck status`, and **Essence Progress**; re-pushing creates a fresh snapshot. Passing an unknown ID, malformed ID, or a `review` card ID exits non-zero on `stderr` with empty `stdout` and zero mutation.

### R-DK-4: Calm Two-View Installable Mobile App

The deck must be installable as a standalone (full-screen, no browser chrome) web app on Android Chrome and desktop, carrying zero secrets in public install metadata, and must display a calm offline notice when the host is unreachable without reload loops.

- **Private data never cached offline:** Authenticated deck views, card payloads, progress snapshots, review comments, and worktree file contents must **never** be persisted in offline browser storage—only unauthenticated public app-shell assets (install metadata, icons, and the offline notice) may be retained offline.
- Lens must never request notification permissions, display badges, register Web Push, or load external CDNs.
- Two top-level tabs:
  - **`Waiting for You (N)`:** Lists only `waiting` `review` cards in queue order (`queue_at` asc, `id` asc; initialized to `created_at` and bumped when deferred) with title, optional project/initiative, kind, worktree/branch summary, timestamp, and `Open` / `Defer` / `Dismiss`. Empty state: `No cards waiting for you`.
  - **`Essence Progress`:** Lists `progress` snapshots (`updated_at` desc, `project_id` asc, `initiative_id` asc) showing three closed alpha cards (**Requirements**, **Software System**, **Work**), each with `state` and `items` (`done`, `in_progress`, `pending`), plus a **`Remove`** action that deletes the snapshot and updates all paired devices live without touching **Waiting for You**. Empty state: `No progress snapshots yet`. Unauthenticated removal must fail closed; authenticated removal of an unknown ID or `review` card ID must be rejected as not found with zero mutation.
- All agent-supplied strings must render strictly as escaped text (never raw HTML/script). Narrow viewports (`<= 768px`) must use a single vertical column with zero document-level horizontal overflow; desktop (`> 768px`) stays clean with no side-by-side diffs.

- **Ex 4.1:** Install metadata, icons, and the offline notice are reachable unauthenticated with zero secrets; after loading authenticated cards, offline browser storage holds zero card, API, or worktree content.
- **Ex 4.2:** With 2 `waiting` `review` cards and 1 `progress` snapshot, `Waiting for You (2)` shows oldest first and `Essence Progress` shows 3 alpha cards.
- **Ex 4.3:** With 0 `waiting` cards and 1 `progress` snapshot, `Waiting for You (0)` shows `No cards waiting for you` while `Essence Progress` stays populated.
- **Ex 4.4 (fail safety):** A `progress` label containing `<script>alert(1)</script>` renders literally with zero script execution.
- **Ex 4.5:** At `390x844`, both views have `scrollWidth <= innerWidth`; when the host is unreachable, the app shows the offline notice without reload loops.
- **Ex 4.6:** Clicking **`Remove`** on the last progress snapshot deletes it live across paired devices, shows `No progress snapshots yet`, and leaves **Waiting for You** unchanged; unauthenticated removal fails closed and targeting a `review` card ID or unknown ID fails with zero mutation.

### R-DK-5: Card Lifecycle & Isolated Per-Card Review Workbench

```plantuml
@startuml
hide empty description

[*] --> waiting : push review card
waiting --> waiting : re-push same ID\n(revision + 1, prior waiter superseded)
waiting --> waiting : Defer\n(move to back of queue, waiter keeps waiting)
waiting --> completed : Complete Review\n(valid worktree/branch;\npublish drafts or 0-comment approval)
waiting --> dismissed : Dismiss\n(drafts stay unpublished)
completed --> [*]
dismissed --> [*]
@enduml
```

Opening a `waiting` `review` card must open the full [`REQ-REVIEW-WORKBENCH`](review-workbench.md) (`R3`–`R13`) workbench scoped strictly to that card's push-time `(worktree, base, branch)` context, authenticated via the paired device session (zero URL tokens). Each card view stays isolated from standalone viewer/review URLs and tokens and from other `(worktree, branch)` pairs; it shares the canonical external `(worktree, branch)` review store so drafts and published comments stay consistent with `lens review export`. **Override of `R9.2` context reload:** a card review view remains pinned to its push-time `branch` and must not switch context on reload after a branch switch.

- Card action bar provides **`Complete Review`**, **`Defer`**, and **`Dismiss`**:
  - **`Complete Review`** must require the active card `revision` and the displayed `snapshot_id`. Missing/unknown/evicted/cross-branch `snapshot_id`, stale `revision` (after in-place supersede), branch switch, or unreadable/deleted worktree must be rejected without publishing drafts or mutating the card. Otherwise it publishes remaining `draft` comments for that `(worktree, branch)` (or records zero-comment approval), transitions `waiting` to `completed`, sets `card.resolved_at` and `card.updated_at` to the RFC 3339 UTC resolution timestamp, persists the card's immutable full `R7` `published` comment snapshot (including `resolved: true` comments, never `draft`) so `lens card export <id> [--include-resolved]` filters deterministically from that frozen snapshot, notifies paired devices live, and unblocks active waiters with exit `0` and the default `resolved`-excluded `review_export` view (`R-DK-6`).
  - **`Defer`** must check matching `revision` (else reject with zero mutation), leave `status: "waiting"`, `resolved_at: null`, any `draft` comments, and any active waiters untouched, update `card.queue_at` and `card.updated_at` to the current RFC 3339 UTC timestamp (moving the card to the back of **Waiting for You**), and notify paired devices live to reorder. **`Defer`** must stay usable even when the worktree was deleted or switched branches.
  - **`Dismiss`** must check matching `revision` (else reject with zero mutation), transition `waiting` to `dismissed` **without publishing any `draft` comments**, set `card.resolved_at` and `card.updated_at` to the RFC 3339 UTC resolution timestamp, notify paired devices live, and unblock waiters with non-zero exit (`outcome: "dismissed"`). **`Dismiss`** must stay usable even when the worktree was deleted or switched branches.
- Mutating any terminal card must be rejected; opening a terminal card renders a read-only summary with no active controls.
- Accessing an unauthenticated card view or action fails closed; accessing an unknown card ID or any non-`review` card ID (including existing `progress:<project_id>:<initiative_id>` IDs) while authenticated is rejected as not found.
- Deleted/unreadable `waiting` card worktrees—or worktrees whose checked-out branch changed prior to opening the card or across `lens stop`/`lens deck` restart—must render an inline unavailable-worktree or branch-mismatch notice (naming the push-time branch vs current branch and never loading wrong-branch files), keeping **`Defer`** and **`Dismiss`** usable and rejecting **`Complete Review`**, while other cards and **Essence Progress** remain usable.

- **Ex 5.1:** Saving 1 `draft` comment and clicking **`Complete Review`** publishes it, retires the card to `completed`, and includes it in `review_export`.
- **Ex 5.2:** Clicking **`Complete Review`** with zero comments retires the card to `completed` with `comments: []`.
- **Ex 5.3:** Clicking **`Defer`** on the top card moves it to the back of **Waiting for You**, keeping `status: "waiting"`, any `draft` comments unpublished, and active waiters blocked. Clicking **`Dismiss`** retires the card to `dismissed` while keeping `draft` comments unpublished (excluded from both `lens card export` and `lens review export`) and unblocking waiters with `"dismissed"`.
- **Ex 5.4 (fail):** Repeat `complete`/`defer`/`dismiss` on a terminal card, stale `revision`, or missing/evicted `snapshot_id` on `complete` is rejected with zero mutation; after a mid-review commit or branch switch, `complete` binds strictly to the displayed `snapshot_id` (or fails on branch switch) while `Dismiss` still succeeds.
- **Ex 5.5 (fail):** Opening a nonexistent card ID or `progress:lens:deck` fails closed when unauthenticated and reports not found when authenticated.
- **Ex 5.6:** Deleting a card's worktree—or switching its branch before opening the card or across restart—shows an inline unavailable-worktree or branch-mismatch notice (never loading wrong-branch files) with **`Defer`** and **`Dismiss`** usable and **`Complete Review`** rejected, while other cards and **Essence Progress** work normally.

### R-DK-6: Blocking Waiter Lifecycle (`push --wait` & `wait`)

```plantuml
@startuml
hide empty description

state "Blocking (rev N)" as blocking
[*] --> blocking : push ~--kind review ~--wait\nor wait <card-id> (card waiting)
blocking --> blocking : Defer\n(card moves to queue back)
blocking --> completed : Complete Review\n(exit 0 + review_export)
blocking --> dismissed : Dismiss\n(exit non-zero)
blocking --> superseded : re-push same ID rev N+1\n(exit non-zero)
blocking --> timeout : --timeout elapsed\n(exit non-zero, card stays waiting)
blocking --> service_stopped : lens stop within 1000ms\n(exit non-zero, resumable after restart)
completed --> [*]
dismissed --> [*]
superseded --> [*]
timeout --> [*]
service_stopped --> [*]

note right of blocking
  Immediate non-blocking outcomes
  on wait <card-id> (R-DK-6 precedence):
  - progress:* -> not_waitable
  - rev N < card.revision -> superseded
  - card already terminal -> completed / dismissed
  - gateway stopped while waiting -> service_stopped
end note
@enduml
```

Short-lived commands (`lens card push` without `--wait`, `lens deck`, `lens <path>`, `lens review`) stay within the `10s` acknowledgment bound. Opt-in waiters (`lens card push --kind review ... --wait [--timeout <SECONDS>]` and `lens card wait <card-id> [--revision <N>] [--timeout <SECONDS>]`) block until a terminal/waiter outcome occurs.

- **Shared pre-checks (`wait` & `push --wait`):**
  1. Invalid `--timeout` (`0`, negative, non-integer) or invalid `--revision` (`0`, non-integer) must exit non-zero on `stderr` with empty `stdout`.
  2. `--kind progress` on `push --wait`, or any `progress:*` ID on `wait` (even if absent, gateway stopped, or combined with `R-DK-3` cross-kind/missing payload flags), must return `{"schema_version":1,"status":"not_waitable"}` immediately (non-zero, zero wait, zero state mutation).
- **`push --kind review ... --wait`:** After Steps 1–2, executes full `R-DK-3` validation, running-gateway and matching deck + review state-directory checks (`R-DK-8`, failing loudly on `stderr` when stopped or mismatched), terminal-ID rejection, and card creation/supersede, then blocks on the created or bumped revision until outcome, timeout, or `lens stop`.
- **Evaluation precedence (`wait <card-id>`):** After Steps 1–2:
  3. Look up `<card-id>` in persisted state (missing → non-zero on `stderr`, empty `stdout`).
  4. If `--revision <N>` is supplied and `N > card.revision`, exit non-zero on `stderr` with empty `stdout`.
  5. If `--revision <N>` is supplied and `N < card.revision`, return `superseded` immediately (non-zero, `"revision": N`, `"resolved_at": card.updated_at`), taking precedence over later terminal states or a stopped gateway.
  6. If the card is already terminal (`completed` / `dismissed`), return that outcome immediately.
  7. If the gateway is stopped, return `service_stopped` immediately (non-zero); otherwise verify matching deck and review state directories (`R-DK-8`) and block until outcome, timeout, or `lens stop`.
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
- **Ex 6.6 (fail):** `push --kind progress --file snap.json --wait` (even while stopped), `push --kind progress --title "Bad" --wait`, and `wait progress:lens:deck` (or `wait progress:missing:card`) exit non-zero immediately with `{"schema_version":1,"status":"not_waitable"}` and zero mutation; `wait progress:lens:deck --timeout 0` (Step 1 precedes Step 2), `push --kind review --title "Check" --wait` while stopped or targeting a terminal `--id`, `--timeout 0`, `--timeout abc`, `--revision 99`, or `wait no-such-id` exit non-zero on `stderr` with empty `stdout`.

### R-DK-7: Live Multi-Device Sync & Resilience

All card pushes, in-place revision bumps, queue reorders (**Defer**), card resolutions (**Complete Review** / **Dismiss**), and progress snapshot updates or removals must propagate live to every connected paired device without manual reload and without clobbering open unsaved draft editors inside a card review view.

- Brief disconnects or host sleep must keep the visible deck usable and reconcile missed updates on reconnect without reload loops.
- Unauthenticated live update connections must fail closed; revoking a paired device must immediately close its active live update stream (`R-DK-2`).

- **Ex 7.1:** Pushing a `review` card updates both paired phone and desktop live; completing it on phone removes it live on desktop while leaving an open draft editor on another card intact.
- **Ex 7.2 (resilience):** Dropping and restoring the connection reconciles missed card/progress changes cleanly without reload loops.
- **Ex 7.3 (fail):** An unauthenticated live update request is denied; revoking a paired device immediately terminates its active stream (`R-DK-2`).

### R-DK-8: Zero Repo Pollution, Owner-Private Persistence & Shutdown Drain

Lens must never write inside any target worktree or `.git/`.

- Deck state (cards, progress snapshots, `last_pairing_origin`, and salted device session hashes) must live in an owner-private directory (`0700` dir, `0600` files) resolved strictly in order: (1) `$LENS_STATE_DIR/deck`, (2) `$XDG_STATE_HOME/lens/deck`, (3) `$HOME/.local/state/lens/deck`.
- Any resolved deck state path whose canonical location (or nearest existing ancestor) equals or lies inside **any** Git worktree or `.git` common directory must fail loudly on `stderr` with zero fallback.
- Every gateway-bound command (`lens deck`, `lens deck pair`, `lens deck status` when running, `lens deck revoke` when running, `lens card push`, `lens card remove` when running, and blocking `lens card wait`) must validate its resolved deck state directory against this rule and, if a deck gateway is already running against a *different* canonical deck state directory **or** a *different* canonical review store directory (`$LENS_STATE_DIR` → `$XDG_STATE_HOME/lens/review` → `$HOME/.local/state/lens/review`), must fail loudly on `stderr` naming the mismatch and instructing `lens stop` rather than reusing the mismatched gateway.
- Unwritable, unsecurable, or corrupt JSON state must fail loudly without truncating persisted files.
- Device sessions, cards, and progress snapshots must survive `lens stop` and restart; in-memory pairing codes clear on `lens stop`. `lens stop` must close all live update streams, unblock waiters (`service_stopped`), and finish atomic writes concurrently within `1000ms`.

- **Ex 8.1:** Full pair, push, review, complete, and export flow leaves every target worktree's `git status` and `.git/` untouched.
- **Ex 8.2:** `lens stop` then `lens deck` preserves paired device sessions, cards, and progress snapshots (active unexchanged pairing codes are invalidated).
- **Ex 8.3 (fail):** `LENS_STATE_DIR` inside any Git worktree, read-only, pointing at corrupt JSON, or mismatched against a running gateway's active deck state dir or review store dir (for example, gateway started under `XDG_STATE_HOME=/tmp/xdg` and caller passing `LENS_STATE_DIR=/tmp/xdg/lens`) exits non-zero on `stderr` with zero repo writes and zero truncation.
- **Ex 8.4:** With open live streams and an active `lens card wait`, `lens stop` completes within `1000ms` unblocking the waiter with `service_stopped`.
