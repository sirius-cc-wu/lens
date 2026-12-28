---
type: "Feature Specification"
title: "Agent-Pushed Review Card Inbox and Mobile PWA Requirements"
description: "Prescriptive black-box requirements, actors, card lifecycle, system sequence diagrams, and external CLI/JSON contracts for lens deck, device pairing, lens card review cards, the Waiting for You PWA view, and isolated per-card review completion."
id: "REQ-WORKTREE-DECK"
status: "proposed"
tags: [requirements, specification, worktree-deck, cards, pwa, pairing]
generated: { by: "agent/thinker", at: "2026-12-29T01:26:00+08:00" }
---

# Agent-Pushed Review Card Inbox and Mobile PWA Requirements

Provenance: [`PROP-AGENT-PUSHED-CARD-INBOX`](../proposals/agent-pushed-card-inbox-and-mobile-pwa.md) · [`PROP-ESSENCE-PROGRESS-DECK`](../proposals/essence-progress-deck-tab.md) · [`PROP-BLOCKING-CARD-WAITERS`](../proposals/blocking-card-waiters.md) · [`REQ-REVIEW-WORKBENCH`](review-workbench.md) · [`VISION`](../../VISION.md) · [`glossary.md`](../glossary.md)

## 1. Purpose, Scope, Actors & Journey

`lens deck` provides a human-pulled (zero push notifications) inbox of agent-pushed `review` cards over a single-port loopback gateway (`127.0.0.1:<port>`), reached privately over `HTTPS` (or directly on loopback for local checks in localhost-secure-context browsers such as Chromium or Firefox; macOS Safari and remote devices require `HTTPS`). It serves an installable Progressive Web App (`PWA`) featuring the **Waiting for You** inbox, storing all state outside target Git repositories with owner-only `0700`/`0600` permissions. Coding agents push `review` cards and read exported review comments exclusively through the `lens card` CLI without agent-specific API coupling or human working-tree management. Standalone `lens <path>` and `lens review` remain unchanged.

### Actors

- **Reviewer (Human):** Starts and stops the deck gateway, pairs and revokes devices, opens the deck on their own schedule via phone or desktop, inspects rendered review cards, writes comments, and chooses **Complete Review**, **Defer**, or **Dismiss**.
- **Coding Agent:** Pushes `review` cards through `lens card push`, checks card status with `lens card list`, and reads exported review comments through `lens card export`.
- *(Supporting external infrastructure, not an actor)*: **Tailscale (`tailscale serve`)** — optional private `HTTPS` reverse proxy configured by the Reviewer so a phone can reach the loopback gateway over the tailnet.

Shared domain vocabulary (**Deck gateway**, **Waiting for You**, **Actionable card**, **Pairing code**, **Paired device session**, **Bare origin**, **Terminal outcome**, **Pull-based inbox**, and **Owner-private external state**) is defined in [`docs/glossary.md`](../glossary.md).

### System Boundary

```mermaid
flowchart LR
    Agent["Coding Agent (CLI)"] -->|"lens card push / list / export"| CLI["lens CLI"]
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
- No blocking CLI waiter commands (`--wait` / `lens card wait`, deferred to [`PROP-BLOCKING-CARD-WAITERS`](../proposals/blocking-card-waiters.md)), no **Essence Progress** tab or `progress` snapshot cards (deferred to [`PROP-ESSENCE-PROGRESS-DECK`](../proposals/essence-progress-deck-tab.md)), and no interactive decision cards (outside the closed `{review}` kind set in `R-DK-3`), chat UI, editor, terminal, or agent runner.

### Happy-Path Journey

1. Reviewer runs `lens deck` and exposes `http://127.0.0.1:<port>` privately through `tailscale serve`.
2. Reviewer runs `lens deck pair --origin https://host.ts.net --label phone`, completes pairing in the browser, receives a persistent paired device session, and installs the PWA.
3. Coding Agent runs `lens card push --kind review --title Review-auth` and receives the card ID immediately (`exit 0`).
4. Phone and desktop update live: **Waiting for You** shows the new `review` card.
5. Reviewer opens the card, inspects rendered specs/diagrams/single-column diffs, adds comments (or none), and clicks **Complete Review**.
6. Lens publishes remaining drafts for that card's `(worktree, branch)` and retires the card live across paired devices.
7. Reviewer taps **Copy Handoff** or **Copy Export** on the completed card summary to paste into an agent chat (or the Coding Agent runs `lens card export <card-id> --json`, online or offline) to read the frozen `published` comments.

### Stopped-Gateway CLI Matrix

| Command | Behavior When Deck Gateway Is Stopped |
|---|---|
| `lens deck` | Starts or reuses per-user service and binds gateway (`R-DK-1`). |
| `lens deck status [--json]` | Never auto-starts; prints stopped state (with offline counts if readable) and exits non-zero (`R-DK-1`). |
| `lens deck pair` | Never auto-starts; exits non-zero on `stderr` instructing `lens deck` (`R-DK-2`). |
| `lens deck devices [--json]` | Offline-capable; reads persisted state without starting service (`R-DK-2`). |
| `lens deck revoke` | Offline-capable; updates persisted store directly (`R-DK-2`). |
| `lens card push` | Fails closed on `stderr` instructing `lens deck` (`R-DK-3`). |
| `lens card list` / `export` | Offline-capable; reads persisted state without starting service (`R-DK-3`). |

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
    App->>Deck: Load PWA shell, waiting cards, live updates
    Deck-->>App: Return shell, waiting cards, live stream
```

### SSD-2: Push Review Card, Complete Review & Export Comments

```mermaid
sequenceDiagram
    actor Agent as Coding Agent
    participant CLI as lens card CLI
    participant Deck as Lens Deck Gateway
    participant App as Phone / Desktop PWA
    actor Reviewer

    Agent->>CLI: lens card push --kind review --title Review-spec
    CLI->>Deck: OC-1 push_card (validate worktree and base, persist waiting card)
    Deck-->>CLI: Return card ID
    CLI-->>Agent: Exit 0 with card ID
    Deck-->>App: Live card arrival update
    Reviewer->>App: Open review card
    App->>Deck: Load isolated review workbench for card worktree
    Deck-->>App: Serve rendered specs, diagrams, and single-column diffs
    Reviewer->>App: Click Complete Review
    App->>Deck: OC-2 resolve_card (complete with revision and snapshot_id)
    Deck->>Deck: Publish remaining drafts and transition waiting to completed
    Deck-->>App: Live card resolved update
    Agent->>CLI: lens card export card-id --json
    CLI-->>Agent: Exit 0 with frozen review_export JSON
```

## 3. Selective Operation Contracts

Only the two multi-entity atomic SSD operations carry explicit contracts below; single-entity CLI and management commands (`R-DK-1`–`R-DK-4`, `R-DK-6`) are governed directly by their rules and acceptance examples.

| ID | Operation | Source / SSD | Preconditions | Postconditions | Failures |
|---|---|---|---|---|---|
| `OC-1` | `push_card(kind, title, path?, base?, id?, project?, initiative?, summary?)` | `SSD-2` (`R-DK-3`) | Running gateway; closed kind `{review}`; `<= 65,536` B compact metadata JSON; valid worktree/base; no second `waiting` card for same `(worktree, branch)` (`R-DK-3`). | Persists `waiting` `review` card (in-place `--id` replace increments `revision` and resets omitted optional fields to `null`) and notifies paired devices live. | Per `R-DK-3`, `R-DK-7`. |
| `OC-2` | `resolve_card(session, card_id, action, revision, snapshot_id?)` | `SSD-2` (`R-DK-5`) | Valid paired session (`R-DK-2`); `waiting` `review` card; matching `revision`; `snapshot_id` required for `complete` (`R-DK-5`). | `complete` sets `resolved_at`/`updated_at`, publishes drafts (or 0-comment approval), freezes full `published` snapshot, and notifies devices live; `defer` updates `queue_at`/`updated_at`, keeps `waiting` and drafts intact, and notifies devices to reorder; `dismiss` sets `resolved_at`/`updated_at`, keeps drafts unpublished, and notifies devices live. | Per `R-DK-2`, `R-DK-5`, `R-DK-7`. |

## 4. Prescriptive Rules & Example Mapping

### R-DK-1: Dedicated Single-Port Deck Gateway (`lens deck`)

`lens deck [--port <PORT>]` must resolve the port in order: (1) `--port <PORT>`, (2) `LENS_DECK_PORT`, (3) `4193`. Invalid ports (`0`, `> 65535`, non-numeric) must exit non-zero on `stderr` without binding. It must bind exclusively on `127.0.0.1:<port>`, leave standalone `lens <path>` and `lens review` sessions untouched, and print `http://127.0.0.1:<port>` plus a `tailscale serve --bg http://127.0.0.1:<port>` hint to `stdout` without invoking `tailscale`.

- When the gateway is already running and neither `--port` nor `LENS_DECK_PORT` is set—or the resolved port equals the active port—`lens deck` must validate both resolved state directories (`R-DK-7`: deck state dir and canonical review store dir) and verify both match the running gateway before reusing it idempotently and exiting `0`.
- When the gateway is already running and an explicit `--port` or `LENS_DECK_PORT` resolves to a *different* port—or either resolved state directory differs from the running gateway—`lens deck` must fail loudly on `stderr` naming the mismatch and instructing `lens stop`—never silently ignoring the port or state directory or stopping active sessions.
- Port bind conflicts with another process must exit non-zero on `stderr` naming the port.
- `lens deck status [--json]` must report `running`, `url`, `port`, `paired_device_count`, and `waiting_card_count`. `--json` must emit `{"schema_version":1,"running":bool,"url":"...|null","port":N|null,"paired_device_count":N,"waiting_card_count":N}` (reading persisted counts offline when stopped and readable, else `0` only if store does not yet exist; failing loudly on corrupt state). Exit `0` when running, non-zero when stopped.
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
- **Fail-closed boundary:** Every deck interaction and live update stream (excluding unauthenticated app-install metadata, bundled icons, offline fallback page, and pairing entry) must verify a valid paired device session and fail closed before inspecting cards, worktrees, or store. Lens must never authenticate via reverse-proxy identity headers alone, must never embed session secrets in URLs, bookmarks, or install metadata, and must disallow external CDNs and inline script execution.

- **Ex 2.1:** Pairing `phone` and `laptop` creates two independent sessions active simultaneously; opening the pairing link before submitting does not consume the code.
- **Ex 2.2 (fail):** Replaying a consumed code or submitting a code older than `300s` is rejected with no session created.
- **Ex 2.3:** `lens deck revoke <phone-id>` immediately closes the phone's open live update stream and rejects its next request while `laptop` stays authorized.
- **Ex 2.4 (fail):** Requesting cards or live updates without a valid paired session (even when sending reverse-proxy identity headers) is rejected before inspecting state.
- **Ex 2.5 (fail):** `--origin http://100.64.0.10:4193`, `--origin https://host.ts.net/extra?x=1`, `--origin ftp://host`, or `lens deck pair` while stopped exits non-zero on `stderr`.
- **Ex 2.6 (fail):** Repeated invalid pairing submissions are rate-limited without leaking code validity; `lens deck revoke no-such-id` exits non-zero on `stderr`.

### R-DK-3: Agent-Pushed Card CLI (`lens card`) & Closed Kind `{review}`

`lens card` must expose `push`, `list`, and `export`.

- **Closed kind & running gateway:** `push` must accept `--kind review` only; missing, unknown, or unsupported kinds (including `progress` and `decision`) must fail closed on `stderr` with empty `stdout` and zero mutation. Pushing while the deck gateway is stopped must fail closed on `stderr` with empty `stdout`.
- **Payload bound:** The compact UTF-8 JSON encoding of `review` push metadata `{"title":...,"project":...,"initiative":...,"summary":...}` (with omitted optional fields encoded as `null`) must not exceed `65,536` bytes (`64 KiB`). Larger inputs must fail closed on `stderr` with an explicit size error and zero silent truncation. *(Worktree files and diagrams read from disk are not bounded by this metadata cap.)*
- **Card identifier grammar:** Valid `--id` values must match `^[A-Za-z0-9][A-Za-z0-9._-]*$` with no `..` substring (rejecting `.`, `..`, leading dots, `:`, whitespace, and path separators).
- **`review` push:** `lens card push --kind review --title <TITLE> [PATH] [--base <REF>] [--id <CARD-ID>] [--project <PROJECT>] [--initiative <INITIATIVE>] [--summary <TEXT>] [--json]` must validate `PATH` (default: cwd) as a non-bare Git worktree with resolvable `base` (`REQ-REVIEW-WORKBENCH` `R1`/`R2`), require non-empty trimmed `title`, and pin the active branch context. `--json` is always the boolean JSON output-format flag across all `lens card` and `lens deck` commands (non-`--json` prints `<card-id>`; `--json` emits `{"schema_version":1,"card":{...}}`).
  - Omitting `--id` assigns a unique card ID (`status: "waiting"`, `revision: 1`, `queue_at: created_at`, `resolved_at: null`).
  - Explicit `--id` matching a `waiting` `review` card for the **same** `(worktree, branch, base)` must replace it in place (`revision + 1`, keeping `id`, `created_at`, and `queue_at` fixed, updating `updated_at`, setting omitted optional flags `--project`/`--initiative`/`--summary` to `null`). Changing `worktree`, `branch`, or `base` on an existing `--id`, or matching a terminal card (`completed`, `dismissed`), must fail closed on `stderr` with zero mutation.
  - Any `review` push (whether `--id` is omitted or specifies a different ID) while another `waiting` `review` card already targets the exact same `(worktree, branch)` must fail closed on `stderr` naming the existing card ID (suggesting `--id <existing-id>` to replace).
- **Card JSON schema (`review`):** `{"id":"...","kind":"review","title":"...","project":"...|null","initiative":"...|null","summary":"...|null","worktree":"...","base":"...","branch":"...","status":"waiting|completed|dismissed","revision":N,"created_at":"...","queue_at":"...","updated_at":"...","resolved_at":"...|null"}` (RFC 3339 UTC timestamps).
- **Offline `list` & `export`:**
  - `lens card list [--kind review] [--status waiting|completed|dismissed] [--json]` runs offline (zero daemon startup). Unknown `--kind` values fail closed on `stderr`. `--json` emits `{"schema_version":1,"cards":[{...}]}`. Listings order by `queue_at` asc, `id` asc.
  - `lens card export <card-id> [--json | --markdown] [--include-resolved]` runs offline with mutually exclusive format flags (default: `--markdown`). JSON emits `{"schema_version":1,"kind":"review","card":{...},"review_export":{...}}` reusing `REQ-REVIEW-WORKBENCH` `R7` schema v1: `completed` cards filter from their immutable persisted `published` comment snapshot (`resolved` excluded unless `--include-resolved` is set, never drifting from later cards); `waiting`/`dismissed` cards read `published` comments from the canonical review store (`$LENS_STATE_DIR` → `$XDG_STATE_HOME/lens/review` → `$HOME/.local/state/lens/review`; `draft` comments are **never** emitted). Unknown `<card-id>`, conflicting flags, or corrupt state must exit non-zero on `stderr` with empty `stdout`.

- **Ex 3.1:** Pushing `--kind review --title "Review auth" --json` creates a `waiting` card (`revision: 1`) and prints `{"schema_version":1,"card":{...}}` with `id`, `revision`, and `status`.
- **Ex 3.2:** Re-pushing `--id auth-spec` (omitting `--summary` previously set to `"old"`) while `waiting` on the same `(worktree, branch, base)` sets `revision: 2` and resets `summary` to `null`.
- **Ex 3.3 (fail):** Re-pushing a `completed` `--id`, changing `worktree`/`branch`/`base` on an existing `--id`, pushing with omitted or different `--id` when a `waiting` card already exists for the same `(worktree, branch)`, supplying `--id .` / `--id ../bad` / `--id a:b`, or pushing while the gateway is stopped exits non-zero on `stderr` with zero mutation.
- **Ex 3.4 (fail):** `--kind progress`, `--kind decision`, or `--kind unknown` exits non-zero on `stderr` with empty `stdout` and zero mutation.
- **Ex 3.5 (fail):** A `70,000`-byte `review` metadata payload exits non-zero on `stderr` naming the `65,536`-byte limit without truncating or persisting.
- **Ex 3.6:** After `lens stop`, `lens card export <review-id> --json` emits `published` comments only (never `draft`, excluding `resolved` unless `--include-resolved`); completing a card freezes its `published` comments for both default and `--include-resolved` exports. `--json --markdown` or `export no-such-id` exits non-zero on `stderr` with empty `stdout`.

### R-DK-4: Calm Installable Mobile Inbox App

The deck must be installable as a standalone (full-screen, no browser chrome) web app on Android Chrome and desktop, carrying zero secrets in public install metadata, and must display a calm offline notice when the host is unreachable without reload loops.

- **Private data never cached offline:** Authenticated deck views, card payloads, review comments, and worktree file contents must **never** be persisted in offline browser storage—only unauthenticated public app-shell assets (install metadata, icons, and the offline notice) may be retained offline.
- Lens must never request notification permissions, display badges, register Web Push, or load external CDNs.
- **`Waiting for You (N)` view:** Lists only `waiting` `review` cards in queue order (`queue_at` asc, `id` asc; initialized to `created_at` and bumped when deferred) with title, optional project/initiative, kind, worktree/branch summary, timestamp, and `Open` / `Defer` / `Dismiss`. Empty state: `No cards waiting for you`.
- All agent-supplied strings must render strictly as escaped text (never raw HTML/script). Narrow viewports (`<= 768px`) must use a single vertical column with zero document-level horizontal overflow; desktop (`> 768px`) stays clean with no side-by-side diffs.

- **Ex 4.1:** Install metadata, icons, and the offline notice are reachable unauthenticated with zero secrets; after loading authenticated cards, offline browser storage holds zero card, API, or worktree content.
- **Ex 4.2:** With 2 `waiting` `review` cards, `Waiting for You (2)` shows oldest first (`queue_at` asc, `id` asc).
- **Ex 4.3:** With 0 `waiting` cards, `Waiting for You (0)` shows `No cards waiting for you`.
- **Ex 4.4 (fail safety):** A card title or summary containing `<script>alert(1)</script>` renders literally with zero script execution.
- **Ex 4.5:** At `390x844`, the inbox has `scrollWidth <= innerWidth`; when the host is unreachable, the app shows the offline notice without reload loops.

### R-DK-5: Card Lifecycle & Isolated Per-Card Review Workbench

```plantuml
@startuml
hide empty description

[*] --> waiting : push review card
waiting --> waiting : re-push same ID\n(revision + 1)
waiting --> waiting : Defer\n(move to back of queue)
waiting --> completed : Complete Review\n(valid worktree/branch;\npublish drafts or 0-comment approval)
waiting --> dismissed : Dismiss\n(drafts stay unpublished)
completed --> [*]
dismissed --> [*]
@enduml
```

Opening a `waiting` `review` card must open the full [`REQ-REVIEW-WORKBENCH`](review-workbench.md) (`R3`–`R13`) workbench scoped strictly to that card's push-time `(worktree, base, branch)` context, authenticated via the paired device session (zero URL tokens). Each card view stays isolated from standalone viewer/review URLs and tokens and from other `(worktree, branch)` pairs; it shares the canonical external `(worktree, branch)` review store so drafts and published comments stay consistent with `lens review export`. **Override of `R9.2` context reload:** a card review view remains pinned to its push-time `branch` and must not switch context on reload after a branch switch.

- Card action bar provides **`Complete Review`**, **`Defer`**, and **`Dismiss`**:
  - **`Complete Review`** must require the active card `revision` and the displayed `snapshot_id`. Missing/unknown/evicted/cross-branch `snapshot_id`, stale `revision` (after in-place replace), branch switch, or unreadable/deleted worktree must be rejected without publishing drafts or mutating the card. Otherwise it publishes remaining `draft` comments for that `(worktree, branch)` (or records zero-comment approval), transitions `waiting` to `completed`, sets `card.resolved_at` and `card.updated_at` to the RFC 3339 UTC resolution timestamp, persists the card's immutable full `R7` `published` comment snapshot (including `resolved: true` comments, never `draft`) so `lens card export <id> [--include-resolved]` filters deterministically from that frozen snapshot, and notifies paired devices live.
  - **`Defer`** must check matching `revision` (else reject with zero mutation), leave `status: "waiting"`, `resolved_at: null`, and any `draft` comments untouched, update `card.queue_at` and `card.updated_at` to the current RFC 3339 UTC timestamp (moving the card to the back of **Waiting for You**), and notify paired devices live to reorder. **`Defer`** must stay usable even when the worktree was deleted or switched branches.
  - **`Dismiss`** must check matching `revision` (else reject with zero mutation), transition `waiting` to `dismissed` **without publishing any `draft` comments**, set `card.resolved_at` and `card.updated_at` to the RFC 3339 UTC resolution timestamp, and notify paired devices live. **`Dismiss`** must stay usable even when the worktree was deleted or switched branches.
- Mutating any terminal card must be rejected; opening a terminal card renders a read-only summary with no mutation controls (**Complete Review**, **Defer**, and **Dismiss** unavailable). For a `completed` card (both immediately upon completion and when reopened), the read-only summary must provide a 1-tap **Copy Handoff** control (copying a ready-to-paste instruction referencing `lens card export <card-id> --json`) and a **Copy Export** control (copying the card's frozen `R7` Markdown export, default `resolved`-excluded, never `draft`), each degrading to visible selectable text if clipboard access is denied; a `dismissed` card must not expose copy-export controls.
- Accessing an unauthenticated card view or action fails closed; accessing an unknown card ID while authenticated is rejected as not found.
- Deleted/unreadable `waiting` card worktrees—or worktrees whose checked-out branch changed prior to opening the card or across `lens stop`/`lens deck` restart—must render an inline unavailable-worktree or branch-mismatch notice (naming the push-time branch vs current branch and never loading wrong-branch files), keeping **`Defer`** and **`Dismiss`** usable and rejecting **`Complete Review`**, while other cards remain usable.

- **Ex 5.1:** Saving 1 `draft` comment and clicking **`Complete Review`** publishes it, retires the card to `completed`, and includes it in `lens card export <id> --json`.
- **Ex 5.2:** Clicking **`Complete Review`** with zero comments retires the card to `completed` with `comments: []`.
- **Ex 5.3:** Clicking **`Defer`** on the top card moves it to the back of **Waiting for You**, keeping `status: "waiting"` and any `draft` comments unpublished. Clicking **`Dismiss`** retires the card to `dismissed` while keeping `draft` comments unpublished (excluded from both `lens card export` and `lens review export`).
- **Ex 5.4 (fail):** Repeat `complete`/`defer`/`dismiss` on a terminal card, stale `revision`, or missing/evicted `snapshot_id` on `complete` is rejected with zero mutation; after a mid-review commit or branch switch, `complete` binds strictly to the displayed `snapshot_id` (or fails on branch switch) while `Dismiss` still succeeds.
- **Ex 5.5 (fail):** Opening a nonexistent card ID fails closed when unauthenticated and reports not found when authenticated.
- **Ex 5.6:** Deleting a card's worktree—or switching its branch before opening the card or across restart—shows an inline unavailable-worktree or branch-mismatch notice (never loading wrong-branch files) with **`Defer`** and **`Dismiss`** usable and **`Complete Review`** rejected, while other cards work normally.
- **Ex 5.7:** Completing a card (or reopening a `completed` card) shows the read-only summary with no mutation controls plus **Copy Handoff** (referencing `lens card export <card-id> --json`) and **Copy Export** (frozen `published` Markdown, zero `draft` comments), falling back to selectable text when clipboard access is denied; reopening a `dismissed` card shows a read-only summary with no mutation or copy-export controls.

### R-DK-6: Live Multi-Device Sync & Resilience

All card pushes, in-place revision bumps, queue reorders (**Defer**), and card resolutions (**Complete Review** / **Dismiss**) must propagate live to every connected paired device without manual reload and without clobbering open unsaved draft editors inside a card review view.

- Brief disconnects or host sleep must keep the visible deck usable and reconcile missed updates on reconnect without reload loops.
- Unauthenticated live update connections must fail closed; revoking a paired device must immediately close its active live update stream (`R-DK-2`).

- **Ex 6.1:** Pushing a `review` card updates both paired phone and desktop live; completing it on phone removes it live on desktop while leaving an open draft editor on another card intact.
- **Ex 6.2 (resilience):** Dropping and restoring the connection reconciles missed card changes cleanly without reload loops.
- **Ex 6.3 (fail):** An unauthenticated live update request is denied; revoking a paired device immediately terminates its active stream (`R-DK-2`).

### R-DK-7: Zero Repo Pollution, Owner-Private Persistence & Shutdown Drain

Lens must never write inside any target worktree or `.git/`.

- Deck state (cards, `last_pairing_origin`, and salted device session hashes) must live in an owner-private directory (`0700` dir, `0600` files) resolved strictly in order: (1) `$LENS_STATE_DIR/deck`, (2) `$XDG_STATE_HOME/lens/deck`, (3) `$HOME/.local/state/lens/deck`.
- Any resolved deck state path whose canonical location (or nearest existing ancestor) equals or lies inside **any** Git worktree or `.git` common directory must fail loudly on `stderr` with zero fallback.
- Every gateway-bound command (`lens deck`, `lens deck pair`, `lens deck status` when running, `lens deck revoke` when running, and `lens card push`) must validate its resolved deck state directory against this rule and, if a deck gateway is already running against a *different* canonical deck state directory **or** a *different* canonical review store directory (`$LENS_STATE_DIR` → `$XDG_STATE_HOME/lens/review` → `$HOME/.local/state/lens/review`), must fail loudly on `stderr` naming the mismatch and instructing `lens stop` rather than reusing the mismatched gateway.
- Unwritable, unsecurable, or corrupt JSON state must fail loudly without truncating persisted files.
- Device sessions and cards must survive `lens stop` and restart; in-memory pairing codes clear on `lens stop`. `lens stop` must close all live update streams and finish atomic writes concurrently within `1000ms`.

- **Ex 7.1:** Full pair, push, review, complete, and export flow leaves every target worktree's `git status` and `.git/` untouched.
- **Ex 7.2:** `lens stop` then `lens deck` preserves paired device sessions and cards (active unexchanged pairing codes are invalidated).
- **Ex 7.3 (fail):** `LENS_STATE_DIR` inside any Git worktree, read-only, pointing at corrupt JSON, or mismatched against a running gateway's active deck state dir or review store dir (for example, gateway started under `XDG_STATE_HOME=/tmp/xdg` and caller passing `LENS_STATE_DIR=/tmp/xdg/lens`) exits non-zero on `stderr` with zero repo writes and zero truncation.
- **Ex 7.4:** With open live streams and an active store write, `lens stop` completes within `1000ms` without leaving truncated state files.
