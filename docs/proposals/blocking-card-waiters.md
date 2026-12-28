---
type: "Proposal"
title: "Blocking Card Waiters (push --wait and lens card wait)"
description: "Deferred proposal capturing opt-in blocking CLI waiter commands for zero-touch phone-to-agent wakeup across parallel worktrees, superseded for initial rollout by 1-tap Copy Handoff and Copy Export on completed cards."
id: "PROP-BLOCKING-CARD-WAITERS"
status: "draft"
tags: [proposal, worktree-deck, cards, cli, waiters, deferred]
generated: { by: "agent/thinker", at: "2026-12-29T01:58:30+08:00" }
---

# Blocking Card Waiters (`push --wait` and `lens card wait`)

Provenance: [`REQ-WORKTREE-DECK`](../requirements/worktree-deck.md) · [`PROP-AGENT-PUSHED-CARD-INBOX`](agent-pushed-card-inbox-and-mobile-pwa.md)

## Status & Rationale for Deferral

Blocking CLI waiters (`lens card push --kind review ... --wait` and `lens card wait <card-id>`) were originally drafted inside `REQ-WORKTREE-DECK` so background coding agents could block on a Unix socket and wake up automatically when a reviewer taps **Complete Review** on their phone.

This capability is deferred out of the initial rollout for two reasons:

1. **Lower implementation risk (`~800–1,200` LOC saved):** Keeps the per-user background service's IPC loop (`src/service/server.rs`) strictly one-shot request/response during initial PWA bring-up instead of adding long-lived blocking connections, waiter registries, revision-supersede wakeups, and `1000ms` waiter shutdown drain barriers.
2. **Simpler day-1 phone handoff:** Because reviewers can open Antigravity directly on their phone, `REQ-WORKTREE-DECK` `R-DK-5` provides 1-tap **Copy Handoff** (copying a ready-to-paste `lens card export <card-id> --json` instruction) and **Copy Export** (copying the frozen `published` Markdown export) on completed cards — solving multi-worktree handoff in `~40` lines of UI with explicit control over which agent conversation receives the review.

## Proposed Capability (If Zero-Touch Wakeup Is Later Needed)

- **Opt-in blocking CLI commands:**
  - `lens card push --kind review ... --wait [--timeout <SECONDS>]`
  - `lens card wait <card-id> [--revision <N>] [--timeout <SECONDS>]`
- **Short-lived command guarantee:** Commands without `--wait` (and `lens deck`, `lens <path>`, `lens review`) stay within the `10s` acknowledgment bound.
- **Evaluation precedence (`wait <card-id>`):**
  1. Invalid `--timeout` (`0`, negative, non-integer) or invalid `--revision` (`0`, non-integer) exits non-zero on `stderr` with empty `stdout`.
  2. Non-waitable kinds (e.g., future `progress:*` IDs) return `{"schema_version":1,"status":"not_waitable"}` immediately (non-zero, zero wait).
  3. Missing `<card-id>` exits non-zero on `stderr` with empty `stdout`.
  4. `--revision <N>` greater than `card.revision` exits non-zero on `stderr` with empty `stdout`.
  5. `--revision <N>` less than `card.revision` returns `superseded` immediately (non-zero, `"revision": N`, `"resolved_at": card.updated_at`), taking precedence over later terminal states or a stopped gateway.
  6. Already-terminal cards (`completed` / `dismissed`) return that outcome immediately.
  7. Stopped gateway returns `service_stopped` immediately (non-zero); otherwise verify matching deck and review state directories and block until outcome, timeout, or `lens stop`.
- **Stdout JSON outcomes:**
  - `completed` (exit `0`): `{"schema_version":1,"card_id":"...","revision":N,"outcome":"completed","completed_at":"...","review_export":{...}}` (default `resolved`-excluded `R7` view).
  - `dismissed` (non-zero): `{"schema_version":1,"card_id":"...","revision":N,"outcome":"dismissed","resolved_at":"..."}`.
  - `superseded` (non-zero): `{"schema_version":1,"card_id":"...","revision":N,"outcome":"superseded","resolved_at":"..."}`.
  - `timeout` (non-zero; card stays `waiting`): `{"schema_version":1,"card_id":"...","revision":N,"status":"timeout"}`.
  - `service_stopped` (non-zero; card stays `waiting`; unblocks within `1000ms` on `lens stop`): `{"schema_version":1,"card_id":"...","revision":N,"status":"service_stopped"}`.
- **Non-terminal `Defer`:** Moves the card to the back of **Waiting for You** without unblocking active waiters.

## Alternative Considered

- **Copy Handoff / Copy Export (shipped in `REQ-WORKTREE-DECK` `R-DK-5`):** Zero background IPC complexity and works seamlessly with Antigravity on mobile; trades off fully automatic terminal wakeup for one explicit paste.

## Re-Entry Trigger

Promote this proposal into `REQ-WORKTREE-DECK` if manual phone-to-Antigravity paste handoff becomes high-friction when reviewing multiple parallel background worktrees.

## Trace

- Base specification: [`REQ-WORKTREE-DECK`](../requirements/worktree-deck.md)
- Parent intent: [`PROP-AGENT-PUSHED-CARD-INBOX`](agent-pushed-card-inbox-and-mobile-pwa.md)
