---
type: "Architecture"
title: "Worktree Deck Gateway, Pairing Auth, Mobile PWA, and Card Review Mount Architecture"
description: "Living technical architecture for lens deck and lens card: isolated deck subsystem, additive ProtocolVersion(1) IPC, single-port loopback gateway, salted cookie auth, owner-private persistence with flock coordination, shared review record locking, dynamic /cards/:id/... review mount, per-device SSE revocation, strict Vanilla TypeScript PWA, and bounded shutdown drain."
id: "ARCH-WORKTREE-DECK"
status: "proposed"
tags: [architecture, worktree-deck, ipc, auth, cookies, pwa, service-worker, sse, persistence]
generated: { by: "agent/thinker", at: "2027-01-01T03:35:00+08:00" }
---

# Worktree Deck Gateway, Pairing Auth, Mobile PWA, and Card Review Mount Architecture

Provenance: [`REQ-WORKTREE-DECK`](../requirements/worktree-deck.md) · [`REQ-REVIEW-WORKBENCH`](../requirements/review-workbench.md) · [`UI-DESIGN-SYSTEM`](../ui/DESIGN.md) · [`VISION`](../../VISION.md) · [`glossary.md`](../glossary.md) · Accepted ADRs: [`ADR-002`](../decisions/adr-002-loopback-viewer-scope.md), [`ADR-017`](../decisions/adr-017-session-plantuml-server.md), [`ADR-022`](../decisions/adr-022-per-user-background-service.md), [`ADR-024`](../decisions/adr-024-background-service-stop-command.md), [`ADR-027`](../decisions/adr-027-native-parser-math-pulldown-cmark-013.md), [`ADR-028`](../decisions/adr-028-unix-only-platform-scope.md), [`ADR-029`](../decisions/adr-029-review-workbench-boundaries.md), [`ADR-030`](../decisions/adr-030-typescript-checked-in-frontend-bundles.md).

## 1. Logical Topology, Module Layout & Integration Hooks

`lens deck` and `lens card` reuse the per-user background service, review workbench renderer/store, and strict Vanilla TypeScript bundle pipeline while isolating deck state, pairing credentials, and gateway routes under `src/deck/` and `web/src/deck/`.

```mermaid
flowchart LR
    CLI["CLI (src/main.rs)"] -->|"deck / card push (IPC)"| IPC["service::{protocol,client,server}"]
    CLI -->|"offline reads / stopped revoke"| STORE["deck::store (.deck.lock flock)"]
    IPC -->|"singleton deck_session"| DS["DeckSession (src/deck/)"]
    DS --> GW["deck::gateway (axum 127.0.0.1:port)"]
    DS --> AUTH["deck::auth (codes, sessions, rate limit)"]
    DS --> STORE
    DS --> EVT["deck::events (SSE + device cancel)"]
    DS --> REG["Shared ReviewStoreLockRegistry"]
    GW -->|"dynamic /cards/:id/..."| REV["review::routes (DeckCard + ExternalCookie)"]
    REV --> REG
    REV --> EVT
    GW --> ASSETS["src/viewer/assets (deck*.js, sw.js, icons)"]
    WEB["web/src/deck/*.ts"] -->|"esbuild (ADR-030)"| ASSETS
```

### Target Module Layout

| Path | Responsibility | GRASP Basis |
|---|---|---|
| `src/deck/mod.rs` | Module exports and `pub(crate)` ports (`DeckStorePort`, `ClockPort`, `EntropyPort`). | Indirection |
| `src/deck/types.rs` | Validated domain types, on-disk JSON schemas (`DeckStateFile`, `FrozenExportFile`), and HTTP/IPC DTOs. | Information Expert, High Cohesion |
| `src/deck/auth.rs` | In-memory hashed pairing codes, salted SHA-256 cookie auth, constant-time compare, per-peer rate limiter, `last_seen_at` throttle. | Information Expert, Protected Variations |
| `src/deck/store.rs` | `AtomicJsonDeckStore` (`0700`/`0600`, `O_NOFOLLOW`), `.deck.lock` `flock` serialization, atomic `deck.json` and `snapshots/<card-id>.json`, offline read-only/revoke paths. | Pure Fabrication, Protected Variations |
| `src/deck/cards.rs` | `push_card` / `resolve_card` orchestration, cross-store `complete` ordering, bounded LRU `CardMountCache` (`MAX_MOUNTED_CARD_SESSIONS = 16`). | Controller, Creator |
| `src/deck/events.rs` | Deck `broadcast` channel and shared `DeviceSseRegistry` (cancels both `/deck/events` and `/cards/:id/review/events` on revoke). | Pure Fabrication, Low Coupling |
| `src/deck/gateway.rs` | Loopback `axum::Router`, public PWA shell, `/pair`, cookie middleware, security headers, `/deck/*` routes, dynamic `/cards/:id` dispatch. | Controller, Low Coupling |
| `src/deck/page.rs` | Escaped HTML shells for inbox, `/pair`, `/offline.html`, and terminal/degraded card views. | Information Expert |
| `src/deck/session.rs` | `DeckSession` staged startup/rollback, `TcpListener`, concurrent `1000ms` shutdown drain, and CLI entrypoints. | Controller |
| `web/src/deck/*.ts` | Strict Vanilla TS modules (`deck.ts`, `deck-api.ts`, `deck-sse.ts`, `deck-ui.ts`, `card-bar.ts`, `pair.ts`, `sw.ts`) built by `scripts/build-web.mjs`. | Low Coupling, High Cohesion |
| `src/viewer/assets/{deck*.js,deck.css,sw.js,offline.html,manifest.webmanifest,icon-192.png}` | Checked-in bundles and public shell assets (`include_str!` for text; `include_bytes!` for PNG icons). | Protected Variations |

### Minimal Hooks in Existing Modules

1. **Repo-agnostic path guard (`src/review/store.rs`):** Extract `ensure_outside_any_git_repository(path)` walking canonical nearest-existing ancestor to filesystem root, rejecting any `.git` file/dir or bare repo (`HEAD` + `objects/` + `refs/`).
2. **Deadlock-free shared lock & disk reload (`src/review/store.rs`, `src/review/state.rs`, `src/service/server.rs`):** Hoist `ReviewStoreLockRegistry` (per-canonical-record-path `Arc<AsyncMutex<()>>`) into `ServiceController` and inject into both `ReviewSession` and `DeckSession`. Expose unlocked internal `load_unlocked` / `save_unlocked` helpers on `AtomicJsonReviewStore` so callers holding a registry guard never re-acquire the same non-reentrant mutex. Every `ReviewAppState` mutation reloads the latest `ReviewRecord` from disk under the registry guard before applying transitions and saving, preventing split-cache overwrites across concurrent standalone and card-mounted sessions.
3. **Parameterized review mount (`src/review/{routes,views,sections,page,state}.rs`, `web/src/review/{review.ts,review-sse.ts,review-comments.ts,review-export-modal.ts,review-ui.ts,core/review-api.ts,core/review-navigation.ts,comments/comment-api.ts,ui/sidebar-and-banners.ts}`):** Add `ReviewMountConfig { mode, auth, base_path, device_cancel }` (`ReviewMountMode::{Standalone, DeckCard}`, `ReviewAuthMode::{CapabilityToken, ExternalCookie}`). Strip `base_path` (not hardcoded `"/review/view/"`) inside `views.rs` `OriginalUri` handlers; prepend `base_path` in `sections.rs` links, `page.rs` diagram/asset URLs, and all frontend `fetch`/`EventSource`/`history.replaceState` calls; skip `inject_capability` and `?token=` when `ExternalCookie`; wire `device_cancel` into `review::routes::events_stream`.
4. **Singleton `deck_session` on controller (`src/service/{protocol,client,server}.rs`, `src/main.rs`, `src/lib.rs`):** Hold a dedicated `deck_session: Option<DeckSession>` slot on `ServiceController` (separate from one-shot `RequestLedger`) so `DeckStatus`/`DeckPair`/`DeckRevoke`/`CardPush` reuse it and `stop()` drains it concurrently alongside `ManagedSession`s.

**`Cargo.toml` delta:** Zero new Cargo dependencies.

## 2. Architectural Rules (`A-DK-1`–`A-DK-9`)

### A-DK-1: Isolation, Pure Production API & Ports

`src/deck/` remains isolated from `ViewerState`, colocates `DeckStorePort`, `ClockPort`, and `EntropyPort` in `src/deck/mod.rs`, and contains zero `#[cfg(test)]` hooks in production.

### A-DK-2: Additive `ProtocolVersion(1)` IPC & `256 KiB` Frame Cap

`src/main.rs` routes `deck` and `card` while preserving `./deck` and `./card` literal paths.

| `ServiceRequest` Variant | Key Fields (all carry `protocol_version`, `request_id`, `invocation_directory`, `state_dir_override`, `xdg_state_home`, `home_dir`) | `ServiceResponse` | When Daemon Has No `DeckSession` |
|---|---|---|---|
| `DeckStart` | `port: u16`, `port_explicit: bool`, `plantuml_server: Option<String>` | `DeckReady { url, port }` / `Rejected` | Starts singleton `DeckSession` (or reuses if port + both dirs match) |
| `DeckStatus` | *(common dir fields only)* | `DeckStatus { running, url, port, paired_device_count, waiting_card_count }` | Client uses non-spawning `endpoint::connect()`; returns `running: false` + offline counts |
| `DeckPair` | `origin: Option<String>`, `label: Option<String>` | `DeckPaired { code, pairing_url }` / `Rejected` | Fails closed (`DeckNotRunning`, never auto-starts) |
| `DeckRevoke` | `target: RevokeTarget` (`Device(String)` \| `All`) | `DeckRevoked { count }` / `Rejected` | Non-spawning probe falls back to offline `.deck.lock` store mutation |
| `CardPush` | `id: Option<String>`, `metadata: CardMetadata`, `path: Option<WirePath>`, `base: Option<String>`, `plantuml_server: Option<String>` | `CardPushed { card }` / `Rejected` | Fails closed (`DeckNotRunning`, never auto-starts) |

- Every gateway-bound request against an active `DeckSession` validates **both** resolved canonical `deck_dir` and `review_dir` against the active session; mismatches fail loudly naming the conflict and instructing `lens stop`.
- Pure offline commands (`lens deck devices`, `lens card list`, `lens card export`) perform zero IPC and never auto-start the daemon.
- `MAX_FRAME_BYTES` increases from `64 KiB` to `262_144` (`256 KiB`) in `src/service/protocol.rs` alongside sibling doc updates (`quality-constraints.md`, `review-workbench.md`, `background-viewer-service.md` req+arch, `oc-07`, `server-stop.md`) in the same code commit. Mixed-version clients sending frames `> 64 KiB` or new variants to an older daemon map `UnexpectedEof`, `BrokenPipe`, `ConnectionReset`, and `MalformedJson` on `Review`/`Deck*`/`CardPush` exchanges to a `lens stop` error. Realizes `R-DK-1`, `R-DK-3`, `R-DK-7`.

### A-DK-3: Loopback Gateway, Security Headers & Public PWA Shell

Binds exclusively on `127.0.0.1:<port>` (`--port` → `LENS_DECK_PORT` → `4193`). Unauthenticated routes are strictly `/manifest.webmanifest` (`display: "standalone"`, `start_url: "/"`, zero secrets), `/icon-192.png`, `/offline.html`, `/sw.js`, and `/pair`.

- `/sw.js` caches **only** `/manifest.webmanifest`, `/icon-192.png`, and `/offline.html`; unreachable navigations fall back to `/offline.html` without reload loops.
- Authenticated/API/HTML/SSE responses emit `Cache-Control: no-store`, `Referrer-Policy: no-referrer`, and CSP with zero external origins, zero inline `<script>`, `form-action 'self'`, and `font-src 'self' data:` (local KaTeX fonts). Realizes `R-DK-1`, `R-DK-4`.

### A-DK-4: Pairing Codes, Persistent Salted Cookie Auth & Rate Limiting

- **Pairing code:** `EntropyPort` generates `16` random bytes encoded as uppercase Crockford/hex (`>= 128` bits). In-memory `PairingEntry` holds `code_hash = sha256(utf8(normalized_code))`, `label: String`, `origin: Option<BareOrigin>`, and `expires_at` (`300s` TTL; cleared on `lens stop`).
- `GET /pair` (including `?code=<code>`) renders the form without consuming the code.
- `POST /pair` accepts `application/x-www-form-urlencoded` (`code=...`), atomically consumes the matching unexpired `PairingEntry`, generates `device_id` (`16` CSPRNG bytes hex), `token_salt` (`16` random bytes hex), and `secret` (`32` random bytes hex), computes `token_hash = sha256(salt_hex || ":" || secret_hex)`, persists `DeviceRecord` + `last_pairing_origin` (when `origin.is_some()`), sets `Set-Cookie: lens_deck_session=<device_id>.<secret>; Path=/; Max-Age=31536000; HttpOnly; Secure; SameSite=Strict` (never downgraded), and returns `303` to `/`.
- Invalid/expired/replayed codes return `HTTP 401` (no cookie). Per-peer sliding-window limiter (keyed on `ConnectInfo<SocketAddr>.ip()`, default `5` failed `POST /pair` attempts per `60s` window) returns `HTTP 429` without revealing code validity.
- All non-public routes parse `<device_id>.<secret>`, look up `DeviceRecord`, verify `token_hash` in constant time before accessing cards/worktrees/stores, and return `HTTP 401` on failure. Reverse-proxy headers (`Tailscale-User-Login`, etc.) are ignored. `last_seen_at` persists at most once per `60s`. Realizes `R-DK-2`.

### A-DK-5: Type-Anchored Domain Model & On-Disk Schemas

| Type / File | Fields & Invariants |
|---|---|
| `CardId` | `^[A-Za-z0-9][A-Za-z0-9._-]*$`, no `..`. |
| `CardMetadata` | Typed struct `{ title: String, project: Option<String>, initiative: Option<String>, summary: Option<String> }` serialized flat (never double-encoded string); compact UTF-8 JSON `<= 65_536` bytes validated pre-IPC and pre-persist. |
| `BareOrigin` | `https://` or loopback `http://127.0.0.1[:port]` / `http://localhost[:port]`; no path, query, fragment, or userinfo. |
| `CardKind` / `CardStatus` | Closed `Review` enum; `Waiting \| Completed \| Dismissed`. |
| `DeckStateDirs` | `{ deck_dir: PathBuf, review_dir: PathBuf }`. |
| `DeviceRecord` | `{ id, label, paired_at, last_seen_at, token_salt, token_hash }`. |
| `CardRecord` | `{ id, kind: "review", title, project, initiative, summary, worktree, base, branch: BranchKey, status, revision, created_at, queue_at, updated_at, resolved_at }`. |
| `deck.json` | `{ schema_version: 1, last_pairing_origin: BareOrigin \| null, devices: DeviceRecord[], cards: CardRecord[] }`. Unsupported `schema_version` fails loudly without truncation. |
| `snapshots/<card-id>.json` | `{ schema_version: 1, card_id, frozen_at, review_export: FrozenReviewExport }` using owned deserializable structs (`state: String`, not `ExportComment`'s `&'static str`), containing full `R7` `published` comments (`include_resolved = true`, zero `draft`). |

Realizes `R-DK-3`.

### A-DK-6: Repo-Agnostic Owner-Private Persistence & `flock` Coordination

- `deck_dir` resolves strictly: `$LENS_STATE_DIR/deck` → `$XDG_STATE_HOME/lens/deck` → `$HOME/.local/state/lens/deck`.
- `review_dir` resolves strictly: `$LENS_STATE_DIR` → `$XDG_STATE_HOME/lens/review` → `$HOME/.local/state/lens/review`.
- `ensure_outside_any_git_repository` rejects any path whose canonical nearest-existing ancestor (walking to filesystem root) contains a `.git` file/dir or bare repo markers (`HEAD` + `objects/` + `refs/`).
- Active dirs/files use `0700`/`0600` permissions and `O_NOFOLLOW` (`deck.json`, `snapshots/`, `snapshots/<card-id>.json`, `.deck.lock`). Every mutating deck operation (including offline `revoke` and `DeckSession` startup) holds short-lived `flock(LOCK_EX)` on `.deck.lock` (never across network `.await`). Writes use temp-file → `sync_all` → rename.
- Offline read-only commands (`status`, `devices`, `list`, `export`) never create directories or `.deck.lock`; missing store yields empty/`0` counts, corrupt JSON or unsupported `schema_version` fails loudly. Offline `lens card export` on `waiting`/`dismissed` cards loads the canonical review record directly by `(card.worktree, card.branch)` without invoking `git` (tolerating deleted/branch-switched worktrees and retaining persisted `orphaned` flags); `completed` cards filter from `snapshots/<card-id>.json`. Realizes `R-DK-3`, `R-DK-7`.

### A-DK-7: HTTP Routes, Dynamic `/cards/:id/...` Dispatch & Cross-Store `Complete`

| Route | Behavior & Status Codes |
|---|---|
| `GET /deck/cards` | `200 { schema_version: 1, cards: CardRecord[] }` ordered by `queue_at` asc, `id` asc; `401` unauth. |
| `GET /deck/cards/:id` | `200 { card, summary: { published_count, unresolved_published_count, handoff_command } \| null }` (`summary` non-null only for `completed`); `404` unknown; `401` unauth. |
| `GET /deck/cards/:id/export` | Query `format=markdown\|json` (default `markdown`), `include_resolved=true\|false` (default `false`); `400` invalid query or non-`completed` card; `404` unknown; `200` frozen snapshot (`no-store`); `401` unauth. |
| `POST /deck/cards/:id/resolve` | Body `{ action: "complete"\|"defer"\|"dismiss", revision: u64, snapshot_id?: u64 }` (`#[serde(deny_unknown_fields)]`); `400` malformed/unknown action or missing `snapshot_id` on `complete`; `401` unauth; `404` unknown; `409` terminal card, stale `revision`, evicted/missing/wrong-branch `snapshot_id`, branch mismatch, or unavailable worktree; `200 { card, summary }`. |
| `GET /cards/:id` & `/cards/:id/*rest` | Dynamic dispatch (never static `.nest`): `401` unauth; `404` unknown; terminal cards render read-only summary (`409` on `/review/*` mutation routes); `waiting` cards re-validate live worktree + `current_branch == card.branch` **even on `CardMountCache` hit** (deleted/unreadable worktree or branch mismatch renders distinct inline danger notices with zero wrong-branch files and `409` on `/review/*` reads/writes); healthy `waiting` cards serve `ReviewMountMode::DeckCard` (`ExternalCookie`, zero `?token=`, `Switch Review Context` suppressed, `409` on `/review/context/reload`). |

- **Cross-store write order on `complete`:** (1) acquire shared `ReviewStoreLockRegistry` lock for `(worktree, branch)`, verify card `waiting`, matching `revision`, live worktree/branch, and that the cached `CardMountCache` `ReviewSession` holds `snapshot_id` for `card.branch` (if evicted or missing, return `409`); (2) via unlocked store helpers, reload fresh `ReviewRecord`, publish remaining `draft` comments, save review record, and construct `FrozenReviewExport`; (3) atomically write `snapshots/<card-id>.json`; (4) atomically commit `deck.json` (`status = Completed`, `resolved_at`, `updated_at`) under `.deck.lock`; (5) evict/stop the card's `ReviewSession` from `CardMountCache`; (6) broadcast `card_resolved`. Crash between (2) and (4) leaves the card `waiting` with drafts already published so retry is idempotent. `dismiss` similarly evicts/stops the card's `ReviewSession` after committing `deck.json`. Realizes `R-DK-5`.

### A-DK-8: Live SSE (`/deck/events` & `/cards/:id/review/events`) & Revocation

- Both `/deck/events` and card-mode `/cards/:id/review/events` register a per-device `watch::Receiver<bool>` handle in `DeviceSseRegistry`. `lens deck revoke` fires matching device handles immediately, closing **both** inbox and open card SSE streams without waiting for the `15s` keepalive.
- Deck SSE events emit JSON `{ type, card?, card_id?, revision?, status?, queue_at? }` for `card_pushed`, `card_updated`, `card_resolved`, and `resync`. Open `/cards/:id/...` pages also subscribe to `/deck/events` to reflect remote `completed`/`dismissed` transitions live.
- On `EventSource.onerror` (both deck and card-mode review SSE), probe `GET /deck/cards` (`cache: "no-store"`): `HTTP 401` immediately closes all streams, clears private DOM/state, and redirects to `/pair`; network/`5xx` shows the calm reconnect banner with bounded backoff (`1s → 2s → 4s → 15s`, zero reload loops), reconciling without clobbering open unsaved draft editors. Realizes `R-DK-2`, `R-DK-6`.

### A-DK-9: Strict Vanilla TypeScript Deck PWA (`ADR-030` + `UI-DESIGN-SYSTEM`)

- Authored in `web/src/deck/**/*.ts` (`strict: true`), registered in `scripts/build-web.mjs` `entries`, compiled into checked-in `src/viewer/assets/deck*.js`, verified by `npm run web:check` (with an allowlist for vendored `katex.min.js` / `mermaid.min.js` when guarding against orphaned `.js` files).
- Realizes `UI-DESIGN-SYSTEM` **Option A**: Editorial Card Stack displaying `card.queue_at` (relative age + UTC tooltip), `← Waiting for You` (`>= 44px`) on open and terminal cards, pinned bottom thumb bar (`z-index: 25` with `scroll-padding-bottom` + `env(safe-area-inset-bottom)` clearance), and stacked `Copy Handoff` + `Copy Export` with scrollable `<textarea>` fallback when clipboard access is denied.
- Renders all agent-supplied strings (`title`, `summary`, `project`, `initiative`, `worktree`, `branch`, `id`, comments) strictly via `textContent` / escaping. Honors `prefers-reduced-motion: reduce`. Realizes `R-DK-4`, `R-DK-5`.

## 3. Resource & Memory Lifecycle

| Resource | Owner | Release / Emergency `Drop` |
|---|---|---|
| `TcpListener` (`127.0.0.1:<port>`) | `DeckSession` HTTP task | Stopped on `shutdown_rx`; socket closed on task drop. |
| `.deck.lock` `flock` fd | Scoped per-store operation | Released on fd drop (never held across network `.await`). |
| In-memory pairing map | `DeckAuth` (`Arc<Mutex<...>>`) | Cleared on consume, TTL expiry, and `lens stop`. |
| Active SSE device cancel handles | `DeviceSseRegistry` | Removed on stream exit; fired on `revoke` or `lens stop`. |
| Mounted card `ReviewSession` cache | `CardMountCache` (`MAX_MOUNTED_CARD_SESSIONS = 16`, LRU) | Stopped on LRU eviction, terminal resolution (`complete`/`dismiss`), and `lens stop`. |

- **Staged startup & rollback:** Validate `DeckStateDirs` outside any Git repo → acquire `.deck.lock` and load/verify `deck.json` → bind `127.0.0.1:<port>` → spawn HTTP task and install singleton `deck_session`. Failure at any step drops prior handles cleanly.
- **Shutdown drain (`lens stop`):** Clears pairing codes, signals global SSE shutdown, stops mounted card `ReviewSession`s, and waits for in-flight atomic writes concurrently within `SHUTDOWN_DRAIN_TIMEOUT = 1000ms`. `Drop` aborts lingering tasks non-blockingly.

## 4. Verification & Testability Boundary

- **Host-testable (zero `#[cfg(test)]` hooks, zero sleeps):** Inject fake `DeckStorePort`, `ClockPort`, `EntropyPort`, `GitPort`, and `ReviewStorePort`; drive routes via `tower::ServiceExt::oneshot` (optional `ConnectInfo<SocketAddr>` extension with loopback fallback in tests); test pairing TTL (`300s`), rate limiter (`5` / `60s`), `last_seen_at` (`60s`), backoff, and `1000ms` drain deterministically with `tokio::time::pause()`. Test `262_144` accepted / `262_145` pre-alloc rejected frames, mixed-version `BrokenPipe`/`ConnectionReset`/`UnexpectedEof`, deadlock-free `complete` + concurrent `ReviewSession` mutations, and terminal-card eviction.
- **Browser end-to-end (`390×844` + desktop Playwright):** Verify zero overflow, `CacheStorage` public-shell-only isolation, non-consuming `GET /pair` + persistent `POST /pair` cookie + `429` rate limit, dynamic `/cards/:id/...` with zero `?token=` and intact `replaceState`, live multi-tab SSE + immediate `revoke` closing both inbox and card streams + `HTTP 401` redirect to `/pair`, deleted-worktree and branch-mismatch degraded views (no `Switch Review Context`), and in-place `completed` `Copy Handoff` / `Copy Export` + `<textarea>` fallback.
- **Manual / target-only check:** Remote phone installability (`icon-192.png`) and `Secure` cookie delivery over `tailscale serve` `HTTPS`.
