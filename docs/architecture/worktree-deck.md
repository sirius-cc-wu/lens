---
type: "Architecture Blueprint"
title: "Worktree Deck Gateway, Pairing Auth, PWA Shell, and Card Review Mount (Seed)"
description: "Provisional draft architecture seed capturing concrete browser/platform mechanisms, internal HTTP/SSE routes, cookie security attributes, and frontend build choices deferred out of REQ-WORKTREE-DECK under Essence concurrent progression."
id: "ARCH-WORKTREE-DECK"
status: "draft"
tags: [architecture, draft-seed, worktree-deck, pwa, service-worker, sse, cookies]
generated: { by: "agent/thinker", at: "2026-12-28T19:20:00+08:00" }
---

# Worktree Deck Gateway, Pairing Auth, PWA Shell, and Card Review Mount (Seed)

> **Essence `draft` Seed:** This compact blueprint captures concrete internal HTTP/SSE routes, browser-platform mechanisms, and build choices routed out of [`REQ-WORKTREE-DECK`](../requirements/worktree-deck.md). It is **non-binding** until expanded to full living architecture (`status: "accepted"`) before implementation.

## 1. PWA Installability & Offline Storage Boundary (`R-DK-4`)

- Gateway must serve unauthenticated `/manifest.webmanifest` (`display: "standalone"`, `start_url: "/"`, zero secrets), bundled PNG/SVG icons, `/offline.html`, and minimal `/sw.js`.
- `/sw.js` must cache **only** unauthenticated public shell assets (`/manifest.webmanifest`, bundled icons, `/offline.html`) in `CacheStorage`.
- Authenticated deck HTML, API responses, card payloads, progress snapshots, review comments, and worktree file contents must **not** be stored in `CacheStorage`.
- Unreachable-host navigation requests must fall back to `/offline.html` without reload loops.

## 2. Pairing, Cookie Auth & HTTP Security Headers (`R-DK-2`)

- `GET /pair` (including `?code=<code>`) must render the pairing form and must **not** consume the code.
- Only `POST /pair` may atomically consume a valid, unexpired in-memory pairing code (held hashed, cleared on `lens stop`), persist a paired device session using only a salted cryptographic hash (never raw tokens), record `last_pairing_origin` when `--origin` was supplied, set an `HttpOnly; Secure; SameSite=Strict` cookie (never downgraded; requires `https://` on macOS Safari and remote devices, while Chromium/Firefox treat `127.0.0.1`/`localhost` as secure contexts), and redirect to `/` (stripping `?code=` from history/bookmarks).
- Expired, malformed, unknown, or replayed codes must return `HTTP 401` with no cookie; repeated failed `POST /pair` attempts must return `HTTP 429` without revealing code validity.
- All HTTP routes and SSE streams except `/manifest.webmanifest`, bundled icons, `/sw.js`, `/offline.html`, and `/pair` must verify the session cookie in constant time and return `HTTP 401` before inspecting cards, snapshots, worktrees, or store.
- Gateway must never authenticate via `Tailscale-User-Login` or proxy headers alone, must set restrictive CSP (zero external CDNs, zero inline `<script>`), `Referrer-Policy: no-referrer`, and `Cache-Control: no-store` on API, HTML, and SSE responses.

## 3. Internal HTTP/SSE Routes & Card Review Mount (`R-DK-5`, `R-DK-7`)

- `GET /deck/cards` serves the current deck cards and progress snapshots for the authenticated session.
- `GET /deck/events` streams Server-Sent Events (`card_pushed`, `card_updated` on in-place revision bump or **Defer** reorder, `card_resolved`, `progress_updated`, `progress_removed`, and `resync` on lag/reconnect) with periodic keepalives and `Cache-Control: no-store`; revoking a device closes its active SSE stream immediately.
- `/cards/<id>/...` mounts the cookie-authenticated review workbench scoped to that card's push-time `(worktree, base, branch)` context (zero `?token=` query parameters; overrides `R9.2` branch-switch context reload; renders an inline unavailable-worktree or branch-mismatch notice with `Defer` and `Dismiss` intact and zero wrong-branch files if deleted or branch-switched before open or across restart).
- Unknown IDs and non-`review` card IDs (including `progress:<project_id>:<initiative_id>`) on `/cards/<id>/...` or card resolution routes must return `HTTP 401` unauthenticated and `HTTP 404` authenticated; removing an unknown or `review` card ID via progress removal must likewise return `HTTP 401` unauthenticated and `HTTP 404` authenticated.
- Stale `revision`, missing/unknown/evicted/cross-branch `snapshot_id` on `complete`, branch switch on `complete`, unreadable/deleted worktree on `complete`, or mutating any terminal card must return `HTTP 409`.

## 4. Frontend Language & Checked-In Bundle Boundary

- New deck PWA code will be authored in strict Vanilla TypeScript (`web/src/**/*.ts`, `strict: true`, `tsc --noEmit` + `esbuild`) outputting checked-in static bundles under `src/viewer/assets/` with a CI anti-drift check so `cargo install --path . --locked` stays pure Rust with zero Node requirement; existing `review-*.js` scripts migrate to TypeScript before `/cards/<id>/...` base-path and cookie-auth parameterization (captured as provisional decision `ADR-030`, plain prose only while `draft`).
