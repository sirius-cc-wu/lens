---
type: "Proposal"
title: "Essence Progress Deck Tab and Progress Snapshots"
description: "Deferred pure-leaf proposal for adding a secondary Essence Progress PWA tab displaying status-only SEMAT Essence three-alpha progress snapshots pushed via lens card push --kind progress."
id: "PROP-ESSENCE-PROGRESS-DECK"
status: "draft"
tags: [proposal, worktree-deck, essence, progress, pwa, deferred]
generated: { by: "agent/thinker", at: "2026-12-29T01:26:00+08:00" }
---

# Essence Progress Deck Tab and Progress Snapshots

Provenance: [`REQ-WORKTREE-DECK`](../requirements/worktree-deck.md) · [`PROP-AGENT-PUSHED-CARD-INBOX`](agent-pushed-card-inbox-and-mobile-pwa.md)

## Status & Rationale for Deferral

This capability was originally drafted inside `REQ-WORKTREE-DECK` alongside the **Waiting for You** review inbox and mobile PWA. Because **Essence Progress** is a pure build-order leaf (zero incoming build dependencies from the gateway, pairing auth, review card store, or `/cards/<id>/...` review workbench), it is deferred out of the initial implementation so the mobile review inbox ships sooner with a smaller blast radius (`~550–850` LOC saved upfront).

## Proposed Capability

- **Secondary PWA tab (`Essence Progress`):** Displays status-only three-alpha SEMAT Essence snapshots (**Requirements**, **Software System**, **Work**) ordered by `updated_at` desc, `project_id` asc, `initiative_id` asc, completely independent of **Waiting for You**. Empty state: `No progress snapshots yet`.
- **CLI extension (`lens card`):**
  - Extend the closed `--kind` set on `lens card push` from `{review}` to `{review, progress}`:
    `lens card push --kind progress (--payload <json|-> | --file <path>) [--json]`
  - Enforce a strict JSON schema rejecting unknown keys at every nesting level (top-level, `alphas`, alpha object, item object), `<= 65,536` UTF-8 bytes:
    `{"id":"progress:<project_id>:<initiative_id>","kind":"progress","project_id":"...","initiative_id":"...","project_title":"...","initiative_title":"...","alphas":{"requirements":{"state":"...","items":[{"label":"...","status":"done|in_progress|pending"}]},"software_system":{...},"work":{...}},"created_at":"...","updated_at":"..."}`
  - Upserts preserve `created_at` and advance `updated_at` without touching **Waiting for You**.
  - Add offline/live `lens card remove <progress-id> [--json]` (and a **`Remove`** action in the UI) that deletes only `progress` snapshots without affecting `review` cards; passing a `review` card ID or unknown ID fails closed.
  - Extend `lens card list [--kind review|progress]` (rejecting `--status` with `--kind progress`) and `lens card export <progress-id>` (rejecting `--include-resolved` on `progress` cards).
  - Add `progress_initiative_count` to `lens deck status --json`.
- **Live sync & security:**
  - Emit `progress_updated` and `progress_removed` SSE events on the existing deck event stream to keep paired devices synchronized live.
  - Render all agent-supplied strings strictly as escaped text (never raw HTML/script).
  - Keep `progress` snapshots outside `CacheStorage` (never cached offline) and inside the same owner-private `0700`/`0600` external deck state directory.
  - Persist `progress` snapshots across `lens stop` and restart.

## Re-Entry Trigger

Promote this proposal into `REQ-WORKTREE-DECK` once the core **Waiting for You** review inbox and mobile PWA are live and validated in daily use.

## Trace

- Base specification: [`REQ-WORKTREE-DECK`](../requirements/worktree-deck.md)
- Parent intent: [`PROP-AGENT-PUSHED-CARD-INBOX`](agent-pushed-card-inbox-and-mobile-pwa.md)
