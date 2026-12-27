---
type: "Improvement Proposal"
title: "Agent-Pushed Card Inbox, Essence Progress Deck, and Mobile PWA"
description: "Proposes a pull-based, agent-pushed card inbox, Essence alpha progress deck, declarative decision cards (including /design-blast-radius), single-column unpushed code diffs, and a PC-hosted mobile PWA over Tailscale without push notifications or GitHub PR sync."
id: "PROP-AGENT-PUSHED-CARD-INBOX"
status: "accepted"
verified: { by: "human:sirius", at: "2026-12-27" }
supersedes_in_part: "PROP-MULTI-PROJECT-ESSENCE-REVIEW"
generated: { by: "agent/thinker", at: "2026-12-27T18:12:00+08:00" }
tags: [proposal, cards, essence, decision-cards, blast-radius, mobile-pwa, pre-pr-review, workbench]
---

# Agent-Pushed Card Inbox, Essence Progress Deck, and Mobile PWA

Status: accepted

## Relationship to `PROP-MULTI-PROJECT-ESSENCE-REVIEW`

[`PROP-MULTI-PROJECT-ESSENCE-REVIEW`](multi-project-essence-review-workbench.md)
remains frozen as the accepted provenance record for Slice 1—the single-worktree
`lens review` workbench and offline `lens review export` command-line interface
(`CLI`) shipped in `v0.4.0` and governed by
[`REQ-REVIEW-WORKBENCH`](../requirements/review-workbench.md) and
[`ADR-029`](../decisions/adr-029-review-workbench-boundaries.md).

This proposal **supersedes only the deferred Slice 2 and Slice 3 plans** of
`PROP-MULTI-PROJECT-ESSENCE-REVIEW` (GitHub pull-request sync/review submission
and Lens-side Git working-tree scanning) based on three sharper boundaries:

1. **GitHub already owns post-push pull-request (`PR`) review.** Polling open
   PRs, tracking continuous integration (`CI`) checks, and submitting hosted PR
   reviews duplicate the GitHub App and web interface.
2. **Agent chat apps already own conversation and steering.** Open-ended
   discussion, follow-up questions, and skill invocation already live in the
   user's agent client (for example, the Antigravity mobile or desktop app).
3. **The human should not manage Git working trees (`worktrees`).** Coding
   agents already know which isolated checkout they own and should push
   reviewable artifacts and progress updates into one calm inbox.

## Decision Sought

Evolve Lens into a **pull-based, agent-pushed Card Inbox, Essence Progress
Deck, and mobile-first pre-push Review Workbench** hosted on the user's own
computer and reachable from desktop browsers or an Android phone as an
installable Progressive Web App (`PWA`, a locally served web app that opens
from a home-screen icon without browser chrome) over private Tailscale
Hypertext Transfer Protocol Secure (`HTTPS`) via `tailscale serve`.

- **No cloud servers or relays:** **$0** on Tailscale's free Personal plan;
  never use public `tailscale funnel`.
- **Pull-only calm (zero push notifications):** Aligns with distraction-free
  phone launchers such as `unscreen`—no notification badges, no buzzers, no
  `ntfy`/webhook/shell hooks, no third-party push relays, and no native Android
  application package (`APK`) wrapper. The user opens the installed Lens PWA
  intentionally to review waiting cards and check progress.
- **Standalone commands preserved:** Ordinary `lens <path>` viewing and
  standalone `lens review` sessions remain unchanged.

### Three-Tool Ecosystem Boundary

| Tool | Role in Workflow |
|---|---|
| **Agent chat app** (e.g., Antigravity mobile or desktop) | Open-ended discussion, steering sessions, and invoking skills (`/design-blast-radius`, planning playbooks) |
| **Lens** (Desktop browser + Android PWA over `tailscale serve`) | Pre-push visual artifacts and asynchronous decisions: **Waiting for You** card stack, **Essence Progress** view, declarative Decision Cards, and rendered spec, diagram, and unpushed-code review |
| **GitHub App / Web** | Post-push PR diffs, hosted review threads, CI logs, approvals, and merging |

## Problem and Motivation

When coding agents work asynchronously across several specifications and local
checkouts, three gaps break flow away from the desk:

1. **No calm asynchronous decision queue.** Pending spec reviews, scope
   analyses, and unpushed code edits scatter across sessions and ephemeral
   local-only network endpoint (`loopback`) URLs with no single stack to drain
   one card at a time.
2. **Pre-push artifacts are trapped on desktop.** Today's desktop-only layout
   shrinks wide PlantUML, Mermaid, and math diagrams into hard-to-read text on
   phone screens without zoom or pan controls (diagrams remain required on
   mobile), and interactive `/design-blast-radius` HTML simulators live as
   throwaway scratch files that require manual copy-paste back into chat.
3. **Unpushed code changes lack single-column change visibility.** Reviewing
   local code changes before pushing requires seeing changed lines without
   cramped side-by-side diffs that break readability on both desktop and phone.

## Core Design Principles

- **Agent-pushed cards, zero worktree management.** Agents push typed review,
  progress, and decision artifacts through a unified CLI (`lens card`). Lens
  does not crawl directories or maintain a repository registry.
- **Calm two-view separation.** Separate human-in-the-loop (`HIL`) actions from
  passive status: **Waiting for You** shows only cards needing review or a
  decision (empty when clear); **Essence Progress** shows active project and
  initiative state even while nothing waits on the user.
- **Agent-harness agnostic push-and-return.** Zero dependency on Antigravity
  internal APIs. Agents receive human outcomes through explicit blocking CLI
  waiters (`lens card push --wait` / `lens card wait <id>`) or offline
  JavaScript Object Notation (`JSON`) export (`lens card export` /
  `lens review export`).
- **Declarative JSON cards, never arbitrary agent scripts.** Lens renders typed
  JSON payloads using its own trusted, mobile-responsive frontend under strict
  Content Security Policy (`CSP`) rules—never embedded agent-authored HTML/JS
  `<script>` frames.
- **Single-column everywhere.** Reading views and unpushed code diffs always
  render in one vertical column; side-by-side diffs are excluded on every
  viewport width.
- **Zero repository pollution and fail-closed inputs.** All Lens state stays
  outside target repositories in owner-private external storage resolved from
  `LENS_STATE_DIR`, `$XDG_STATE_HOME/lens`, or `$HOME/.local/state/lens`
  (matching [`ADR-029`](../decisions/adr-029-review-workbench-boundaries.md)).
  Unknown card kinds, schemas, versions, alphas, or malformed payloads fail
  closed—rejecting invalid input without mutating stored state.

## Proposed Surfaces

### View 1 — Waiting for You (Push-Driven Card Stack)

Pending cards from one or more agent sessions accumulate in one ordered stack
for intentional, distraction-free review:

- **Requirement and design review cards (`review`):** Open inside the
  workbench scoped to the pushed worktree, rendering Markdown, frontmatter,
  PlantUML, Mermaid, and math natively. Previously `Reviewed` Markdown sections
  whose normalized hash changed (`Updated` in `REQ-REVIEW-WORKBENCH` `R5`)
  render with distinct highlight styling so re-review focuses immediately on
  what moved.
- **Unpushed local code review cards (`review`):** Open local unpushed code
  changes under **Code & Tests** using single-column unified diff / changed-line
  inspection with line-anchored comments on surviving working-tree lines.
- **Declarative decision cards (`decision`, Slice 4):** Typed JSON cards
  starting with **`/design-blast-radius`**, rendering the verdict, live
  lines-of-code (`LOC`) and subsystem budget meter, `Keep` / `Drop / Delegate`
  / `Defer to Proposal` toggles, build-dependency and value-coupling warnings,
  affected-subsystems boundary-leak check, and one-tap **Submit**.

#### Review-Card Completion Trigger

Standalone `lens review` keeps incremental `Publish for Agent` (`R6`) unchanged.
When opened from a pushed `review` card, an explicit **Complete Review** action
publishes ready draft comments (or records zero-comment approval), retires the
card from **Waiting for You**, and unblocks any waiting agent CLI.

### View 2 — Essence Progress Deck

A secondary tab powered by the Software Engineering Method and Theory Essence
framework (`SEMAT / Essence`), displaying three alpha state cards updated by
agents as work progresses:

```text
Tabs: [Waiting for You (2)] [Essence Progress]

Project: lens — Card Inbox & Mobile PWA
+-------------------------+-------------------------+-------------------------+
| Requirements            | Software System         | Work                    |
| State: Acceptable       | State: Demonstrable     | State: Under Control    |
| [x] Rules defined       | [x] Architecture doc    | [x] Tests passing       |
| [x] 0 open questions    | [x] Gate 1 passed       | [~] Unpushed changes    |
| [ ] Human reviewed      | [ ] Qualification doc   | [ ] Ready for PR        |
+-------------------------+-------------------------+-------------------------+
```

Snapshots are keyed by explicit `(project_id, initiative_id)` deduplication
keys with a closed set of three alphas (`Requirements`, `Software System`,
`Work`) and closed checklist item states (`done` / `[x]`, `in_progress` / `[~]`,
`pending` / `[ ]`). Progress snapshots are pure typed JSON payloads—Lens does
not read repository files or parse frontmatter for them. Unknown alphas, invalid
item states, or missing required fields fail closed without overwriting the
previous persisted snapshot.

### Workbench Extensions (`lens review`, Slice 2)

Three improvements work immediately in standalone `lens review` before Slice 3:

- **Mobile-first responsive layout:** Collapse the fixed changed-file sidebar
  into a slide-over drawer on narrow screens, auto-hide the top bar during
  downward scroll, render all PlantUML, Mermaid, math, and dependency Scalable
  Vector Graphics (`SVG`) inline without breaking the single-column flow, allow
  horizontal scrolling for wide math equations, and add a tap-to-zoom fullscreen
  lightbox supporting pinch-to-zoom, pan/drag, Reset/Close controls, and
  landscape orientation.
- **Changed-section highlight and single-column unpushed diff:**
  - Highlight sections in the existing `R5` `Updated` state (previously
    `Reviewed` sections whose normalized hash changed in a newer snapshot) with
    a distinct visual color—zero new baseline schema required.
  - Add a single-column unified diff / changed-line view for **Code & Tests**
    comparing `R2`'s `merge-base(base, HEAD)` through the current working tree
    (amending `REQ-REVIEW-WORKBENCH`'s line-diff non-goal while keeping
    side-by-side diffs excluded). `R6` `lines` comment anchors remain strictly
    on existing working-tree lines (`1..=line_count`); deleted diff lines render
    as read-only context, preserving `R6`/`R7` schema v1 compatibility.
- **Resolve and reopen published comments:** Add a **Resolve** / **Reopen**
  toggle on `published` comments so already-addressed questions, nits, and
  blockers collapse out of the active inline view (remaining inspectable under
  a resolved toggle) and are excluded by default from `lens review export`
  across multi-round reviews. Exact comment-lifecycle and export-filtering
  rules are formalized in Slice 2 `docs/requirements/review-workbench.md`,
  extending `R6`/`R7` additively while keeping `draft` exclusion and immutable
  `snapshot_sha`/`snippet` intact.

## Architecture, Authentication, and Trust Boundaries

### Single-Port Gateway and Scoped ADR Amendments

`lens deck` introduces **one dedicated single-port loopback gateway**
(`127.0.0.1:<port>`), serving the PWA shell, card inbox, Essence Progress view,
and isolated per-card workbench paths (`/cards/<id>/...`). Standalone
`lens <path>` and `lens review` keep their ephemeral `127.0.0.1:0` listeners
untouched. Introducing this dedicated gateway will be formalized in a **new**
Layer 3 ADR in Slice 3 documenting the scoped exception to
[`ADR-002`](../decisions/adr-002-loopback-viewer-scope.md) and
[`ADR-022`](../decisions/adr-022-per-user-background-service.md), leaving
accepted ADR bodies immutable. Each `/cards/<id>/...` route stays isolated from
`ViewerState`, preserving
[`ADR-029`](../decisions/adr-029-review-workbench-boundaries.md) `I1`.

### Persistent PWA Authentication

Ephemeral per-restart `?token=` query strings break bookmarked/installed Android
PWAs and Chrome manifest fetches (`HTTP 401` on every restart), while static
URL tokens leak credentials into bookmarks and logs. `lens deck` instead uses
one-time device pairing accessed consistently over the `tailscale serve` HTTPS
origin (`https://<machine>.<tailnet>.ts.net`) from **both** desktop browsers
and Android phones:

1. `lens deck pair` emits a short-lived single-use pairing URL/code on the host.
2. Exchanging it over the HTTPS origin sets a revocable
   `HttpOnly; Secure; SameSite=Strict` session cookie backed by owner-private
   salted token hashes in external state (`0700`/`0600`), avoiding insecure
   cookie downgrades and ensuring identical behavior on Android Chrome, desktop
   Chromium/Firefox, and macOS Safari.
3. Lens **never** trusts spoofable `Tailscale-User-Login` headers alone and
   **never** embeds static secrets in bookmarks or the PWA manifest.
4. Every request outside the unprivileged PWA manifest/icons and pairing
   exchange fails closed with `HTTP 401` before touching any card, file, or
   store.

```mermaid
flowchart LR
    Agent["Coding Agents (agy or any CLI)"] -->|"lens card push / wait / export"| CLI["lens CLI"]
    CLI <-->|"local IPC"| Daemon["lens Rust Daemon (127.0.0.1 + SSE)"]
    Daemon <--> Store["External Private State (0700 / 0600)"]
    Daemon <-->|"loopback proxy"| TS["tailscale serve (HTTPS in tailnet)"]
    TS <-->|"HTTPS in tailnet"| PhonePWA["Android Chrome PWA & Desktop Browser"]
```

Live updates use Server-Sent Events (`SSE`, one-way HTTP update streaming)
exclusively through the `tailscale serve` HTTPS origin for both desktop and
mobile browsers, with zero third-party relay servers and zero background push
hooks.

### Closed Initial Sets, CLI Contract, and Payload Bounds

The unified `lens card` CLI (`push`, `wait`, `export`, `list`) starts in
Slice 3:

- **Slice 3 closed card kinds:** `{review, progress}`. Any unknown or deferred
  kind (including `decision` before Slice 4) fails closed with a non-zero exit
  and structured error without mutating stored state.
- **Slice 4 closed decision schemas:** Adds `decision` with initial closed set
  `{schema: "design-blast-radius", schema_version: 1}`. Unknown schema IDs or
  versions, missing required fields, or raw HTML/`<script>` payloads fail
  closed at push time.
- **IPC payload bound:** The existing local interprocess communication (`IPC`)
  frame cap is `64 KiB` (per
  [`quality-constraints.md`](../requirements/quality-constraints.md)). Payloads
  exceeding `64 KiB` must never truncate silently—they must fail closed with an
  explicit size error or hand off via an owner-private staged file reference
  (exact mechanism locked in Slice 3/4 architecture).

### Multi-Computer Support

Two multi-computer scenarios are supported cleanly without cloud relays or
cross-machine repository syncing:

- **Multiple viewing devices on one host (Slice 3):** `lens deck pair` issues
  an independent revocable session cookie per paired browser or device, so a
  phone, laptop, and desktop can all view one host computer's `lens deck`
  simultaneously.
- **Multiple agent host computers (Slice 5 — unified host switcher):** When
  coding agents run on more than one computer (for example, a home PC and a
  work PC), each computer continues to run its own local `lens` daemon so
  `review` cards read local worktrees directly with zero cross-machine
  repository syncing. Until Slice 5, each host is reachable as its own paired
  `tailscale serve` URL; Slice 5 adds a **multi-computer host switcher** inside
  the PWA so the user can switch across paired Tailscale computers from one
  interface, showing per-host online/offline reachability and keeping each host
  independent (one sleeping computer never blocks access to another awake
  computer). Exact cross-origin authentication and PWA shell caching rules are
  locked in Slice 5 architecture.

### Blocking `--wait` Waiter Lifecycle

Ordinary `lens <path>` and `lens review` commands print a URL and return
quickly, keeping their `10s` acknowledgment bound so the terminal never hangs
([`quality-constraints.md`](../requirements/quality-constraints.md)). Opt-in
long-lived waiters (`lens card push --wait` and
`lens card wait <id> [--timeout <duration>]`) intentionally stay open until a
human acts on an actionable **Waiting for You** card (`review` in Slice 3,
`decision` in Slice 4), defining explicit terminal states:

| Event | Exit & Output |
|---|---|
| `--wait` / `wait` invoked on an `Essence Progress` (`progress`) card | Fails closed immediately with non-zero exit and `not_waitable` status (`Essence Progress` cards are status-only on View 2 with no Submit/Complete action; zero wait, zero state mutation on `push --wait`) |
| Human completes / submits card | Exit `0` with decision or export JSON on `stdout` |
| Caller `--timeout` expires | Non-zero exit with `timeout` status |
| Human dismisses or defers card | Non-zero exit with `dismissed` / `deferred` status |
| Same card ID is superseded by a re-push | Non-zero exit with `superseded` status |
| Daemon stops (`lens stop`, [`ADR-024`](../decisions/adr-024-background-service-stop-command.md); `1000ms` drain per [`ADR-029`](../decisions/adr-029-review-workbench-boundaries.md)) or restarts | Exits promptly within drain bound with retryable `service_stopped` status; agent reconnects via `lens card wait <id>` against persisted state |

## Revised Vertical Slices and Multi-Requirement Decomposition

Each downstream slice maps to one cohesive living specification so Gate 1,
implementation, and Gate 2 stay within the human review budget:

| Slice | Scope | Living Specification | Status |
|---|---|---|---|
| **Slice 1** | Single-worktree `lens review` workbench, per-section `Reviewed`/`Updated`, anchored comments (`Draft` → `Published`), and offline `lens review export` | [`docs/requirements/review-workbench.md`](../requirements/review-workbench.md) | Shipped in `v0.4.0` ([`ADR-029`](../decisions/adr-029-review-workbench-boundaries.md)) |
| **Slice 2** | Mobile-first `lens review` (drawer, auto-hiding header, inline SVG + zoom lightbox), distinct `Updated` Markdown section highlight, single-column unified diff / changed-line view for unpushed code (`lines` anchors preserved on surviving lines), and Resolve/Reopen for published comments (excluded from default export; additive `R6`/`R7` extension) | Extends [`docs/requirements/review-workbench.md`](../requirements/review-workbench.md) | Proposed |
| **Slice 3** | Dedicated single-port `lens deck` gateway (new Layer 3 ADR for scoped `ADR-002`/`ADR-022` exception), one-time pairing cookie auth over `tailscale serve` HTTPS, PWA manifest, **Waiting for You** & **Essence Progress** views, `lens card` CLI (`{review, progress}`, fail-closed on deferred kinds and `progress --wait`), **Complete Review** action, and `--wait` lifecycle | New `docs/requirements/worktree-deck.md` | Proposed |
| **Slice 4** | Declarative `decision` cards in `lens card` starting with `{schema: "design-blast-radius", schema_version: 1}`, interactive `Keep` / `Drop / Delegate` / `Defer to Proposal` toggles, live budget/dependency/boundary-leak checks, and decision return | New `docs/requirements/decision-cards.md` | Proposed |
| **Slice 5** | Multi-computer host switcher in the PWA across multiple paired Tailscale Lens hosts, per-host reachability status, and offline-host independence | Extends `docs/requirements/worktree-deck.md` (or new `docs/requirements/multi-host-deck.md`) | Proposed |

## Alternatives Considered and Accepted Trade-Offs

| Decision | Rejected Alternative | Accepted Trade-Off |
|---|---|---|
| **Pull-only calm (zero notifications)** | `ntfy` / webhooks / Web Push / native Android listener APK | User checks Lens intentionally (matching `unscreen`); gains zero buzzers, zero third-party relays, and zero APK maintenance |
| **PC-hosted PWA over `tailscale serve`** | Cloud-hosted VPS, plain-HTTP loopback cookies, or native Kotlin/Dioxus Android app | Both desktop and phone review use the `tailscale serve` HTTPS origin and require the host PC to be awake; gains $0 cost, zero cloud servers, identical `Secure` cookie behavior on macOS Safari and Android Chrome, and instant UI updates without USB reinstalls |
| **One-time pairing cookie** | Ephemeral `?token=` URLs or trusting `Tailscale-User-Login` headers alone | Requires one-time pairing per browser/phone; prevents restart `HTTP 401` breakage, bookmark secret leakage, and loopback header spoofing |
| **Agent-pushed inbox (`lens card`)** | Lens-side Git worktree scanner & repo registry | Depends on agents invoking `lens card push`; eliminates disk crawling, repo registries, and user worktree management |
| **Blocking `--wait` CLI** | Direct integration with Antigravity private APIs | Waiting CLI processes must handle timeouts and `service_stopped` reconnects; stays 100% agent-harness agnostic |
| **Single-column unified diff (read-only deleted context)** | Side-by-side diff or deleted-line comment anchors | Comments anchor on surviving working-tree lines or files rather than deleted lines; stays readable on desktop/phone and keeps `R6`/`R7` schema v1 intact |
| **Per-host local daemon + Slice 5 PWA host switcher** | Central relay syncing repos across machines | An offline computer's local worktrees stay unreachable until it wakes (other awake hosts remain usable); gains zero repository copying and zero cloud relay |

## Explicit Non-Goals

- No push notifications, notification badges, `ntfy`/webhook/shell hooks, or
  third-party notification relays.
- No native Kotlin, Compose, or Dioxus Android APK wrapper.
- No GitHub PR sync, CI check polling, background `git fetch`, or GitHub review
  submission.
- No Lens-side Git worktree discovery, repository registry, or state files
  written inside target repositories.
- No side-by-side diff view on desktop or mobile.
- No arbitrary agent-authored HTML/JS `<script>` WebViews for decision cards.
- No cloud hosting, hosted relay service, cross-machine repository syncing, or
  public `tailscale funnel` exposure.
- No embedded chat interface, code editor, terminal manager, agent runner, or
  large language model (`LLM`) API integration inside Lens.
- No coupling to Antigravity private APIs or internal session formats.

## Trace

- Product vision: [`VISION.md`](../../VISION.md)
- Prior accepted Slice 1 proposal: [`PROP-MULTI-PROJECT-ESSENCE-REVIEW`](multi-project-essence-review-workbench.md)
- Shipped Slice 1 requirements: [`REQ-REVIEW-WORKBENCH`](../requirements/review-workbench.md)
- Quality & IPC bounds: [`quality-constraints.md`](../requirements/quality-constraints.md)
- Loopback security boundary: [`ADR-002`](../decisions/adr-002-loopback-viewer-scope.md)
- Per-user background service: [`ADR-022`](../decisions/adr-022-per-user-background-service.md)
- Shutdown drain bound: [`ADR-024`](../decisions/adr-024-background-service-stop-command.md)
- Review workbench isolation & persistence: [`ADR-029`](../decisions/adr-029-review-workbench-boundaries.md)
