---
type: "Feature Specification"
title: "In-Browser Source Code Rendering Requirements"
description: "Product requirements, user stories, example mapping, and acceptance criteria for rendering qualifying repository source files directly within the Lens browser viewer with complete removal of VS Code integration."
id: "FEAT-01-REQ-SOURCE-RENDERING"
status: "implemented"
scope: "Lens"
tags: [requirements, specification, source-code, viewer, example-mapping]
---

# In-Browser Source Code Rendering Requirements

## 1. Problem Statement & User Value

In Lens, architecture, design, and decision documents frequently reference manifests (`Cargo.toml`, `package.json`), configuration files, test fixtures, and core implementation files (e.g. `[markdown.rs](../src/markdown.rs#L42)`).

Under the previous behavior defined in ADR-021, selecting a qualifying relative source link forced an external application handoff by opening Visual Studio Code via `vscode://file/...`. This introduced major usability and design issues:
- **Disruptive Context Switching:** Reading documentation is primarily an inspection workflow. Developers want to verify types, check logic, or review function signatures without their desktop editor stealing OS focus or opening a separate window.
- **Platform & Environment Failures:** On machines where VS Code is not installed, in browser-based containers, or over remote headless sessions, selecting a source link results in browser error alerts or dead-ends (`The address wasn't understood` or `No application is registered to handle this link`).
- **Awkward Prose Presentation:** Appending `(opens in VS Code)` into every source link cluttered prose and interrupted reading flow.
- **Unnecessary Third-Party Coupling:** Lens should be a self-contained, offline-first tool, independent of any specific commercial editor or proprietary protocol.

### Product Goal

Enable developers and technical writers to inspect referenced repository source files directly inside the Lens browser interface with **zero external VS Code integration**. Source links navigate seamlessly to a clean, line-numbered, in-browser code view that supports deep linking to specific lines or ranges, visual line highlighting, on-demand rendering for newly created supported documents, and automatic refresh upon file changes.

---

## 2. User Stories

### Story 1: In-Browser Source Inspection
**As a** developer or architect reading repository documentation in Lens,  
**I want to** click a relative link to an implementation or configuration file and view its contents directly in Lens,  
**So that** I can inspect the referenced code without leaving my browser or context-switching to an external editor.

### Story 2: Deep-Link Line & Range Targeting
**As a** technical writer referencing specific functions or blocks in documentation,  
**I want to** link to specific source lines or ranges using standard fragments (e.g., `#L42` or `#L42-L60`),  
**So that** when readers click the link, Lens automatically scrolls to and visually highlights the targeted line or range in the source view.

### Story 3: Clean, Self-Contained Typography
**As a** reader reviewing architectural documentation in Lens,  
**I want** source links to render as clean, natural hypertext without external editor tags or `(opens in VS Code)` badges,  
**So that** reading flow is undisturbed.

---

## 3. Collaborative Requirements Discovery (Example Mapping)

```text
                           ┌────────────────────────────────────────────────────────┐
                           │                       User Story                       │
                           │   Render qualifying source code directly in browser;   │
                           │         completely remove VS Code integration          │
                           └──────────────────────────┬─────────────────────────────┘
                                                      │
         ┌───────────────────┬────────────────────────┼────────────────────────┐
         ▼                   ▼                        ▼                        ▼
    ┌──────────┐       ┌───────────┐            ┌───────────┐            ┌───────────┐
    │  Rule 1  │       │  Rule 2   │            │  Rule 3   │            │  Rule 4   │
    │ Route &  │       │ Secure    │            │ Line      │            │ Content   │
    │ Rewrite  │       │ On-Demand │            │ Targeting │            │ Guards    │
    └────┬─────┘       └─────┬─────┘            └─────┬─────┘            └─────┬─────┘
         │                   │                        │                        │
         ├─────────┐         ├─────────┐              ├─────────┐              ├─────────┐
         ▼         ▼         ▼         ▼              ▼         ▼              ▼         ▼
     [Ex 1.1]  [Ex 1.2]  [Ex 2.1]  [Ex 2.2]       [Ex 3.1]  [Ex 3.2]       [Ex 4.1]  [Ex 4.2]
     Relative  Doc route Validated Root-crossing  #L42 /    Malformed      Binary    >2 MB
     file link takes     regular   or 401         #L42-L60  fragments      rejected  takes
     -> /source priority file      rejected       highlight preserved      notice    precedence
```

### Business Rules & Concrete Examples

#### Rule 1: Link Resolution & Total VS Code Elimination
*Relative links in Markdown documents targeting qualifying non-document source files must rewrite to `/source/{path}` with valid line fragments (`#L<pos>` or `#L<start>-L<end>` where `1 <= start <= end`), while qualifying `.md`, `.markdown`, and `.puml` files—including newly created ones inside the session root—must route to `/documents/{path}` (preserving authored fragments/queries) and must never route to `/source/`. On non-document source links, malformed line fragments, unsupported query suffixes, and disallowed paths must retain their authored destinations. Lens must not generate `vscode://` URLs or `(opens in VS Code)` text.*
- **Example 1.1 (Standard source link):** A document contains `[Main](src/main.rs#L10)`. Lens rewrites the destination to `/source/src/main.rs?token=...#L10`. No `(opens in VS Code)` span is appended.
- **Example 1.2 (Markdown precedence):** A document contains `[Architecture](docs/architecture.md)`. Because `docs/architecture.md` is a supported Markdown document, it routes to `/documents/docs/architecture.md?token=...` rather than `/source/`.
- **Example 1.3 (Authored vscode link):** An authored external link `[Link](vscode://file/...)` is treated as an ordinary external URL without validation or special handling.
- **Example 1.4 (Newly created Markdown/PlantUML document):** A visible, non-symlink document created inside the session root after startup (e.g., `docs/requirements/harness-selection/host-selection.md#overview`) rewrites to `/documents/docs/requirements/harness-selection/host-selection.md?token=...#overview` (not `/source/...`) and is admitted on demand so it renders as formatted Markdown upon navigation, with zero `(opens in VS Code)` text.
- **Example 1.5 (Hidden/outside newly created Markdown file):** `.private.md` or `../outside.md` is rejected by containment and hidden-component rules, preserves its authored destination, and returns HTTP 404 on both `/documents/...` and `/source/...`.
- **Example 1.6 (Malformed line fragment or query suffix on non-document source link):** `[BadZero](src/main.rs#L0)`, `[BadText](src/main.rs#Lx)`, `[Inverted](src/main.rs#L60-L42)`, and `[Query](src/main.rs?raw=1)` preserve their authored destinations without rewriting to `/source/...`.
- **Example 1.7 (Colon in POSIX filename):** A relative link authored per RFC 3986 as `[Report](./report:section)` to a valid visible repository file `report:section` rewrites to `/source/report%3Asection?token=...` and renders with HTTP 200 (and direct requests to `/source/report:section` or `/source/report%3Asection` also render with HTTP 200) rather than being misclassified as a URI scheme.

#### Rule 2: Session Authentication, Containment & Document Exclusion
*Every request to `/source/*` and `/source-revisions/*` must present a valid session token (otherwise HTTP 401), must validate that the target is a non-document regular, visible, readable file strictly inside the session root (otherwise HTTP 404 without leaking existence or size), and must reject `.md`, `.markdown`, and `.puml` files on both `/source/*` and `/source-revisions/*` with HTTP 404.*
- **Example 2.1 (Valid source file):** Navigating to `/source/src/markdown.rs?token={valid_token}` resolves the file inside the session root, loads its text, and renders the source viewer page with HTTP 200.
- **Example 2.2 (Missing or invalid session token):** Requesting `/source/src/markdown.rs` without `?token=...` or with an incorrect token returns HTTP 401 before any filesystem inspection.
- **Example 2.3 (Path traversal attempt):** A request to `/source/../../etc/passwd?token=...` or `/source/../secret.txt?token=...` fails containment checks and returns the standard document unavailable 404 page.
- **Example 2.4 (Hidden file rejection):** Requesting `/source/.git/config?token=...` or `/source/.env?token=...` (even if oversized or binary) fails hidden-component checks and returns HTTP 404 rather than revealing file size or binary status.
- **Example 2.5 (Symlink rejection):** Requesting a symlinked file inside the repository returns HTTP 404.
- **Example 2.6 (Directory or special file rejection):** Requesting `/source/src?token=...` or a non-regular special file (FIFO/socket/device) returns HTTP 404 without attempting directory listing or blocking.
- **Example 2.7 (Missing or unreadable regular file):** Requesting `/source/src/missing.rs?token=...` or an unreadable file (permission denied) returns HTTP 404 (`Document unavailable`).
- **Example 2.8 (Direct source request for Markdown/PlantUML):** Requesting `/source/README.md?token=...` or `/source/architecture.puml?token=...` returns HTTP 404 (`Document unavailable`) because supported document formats are served only via `/documents/...`.

#### Rule 3: Line Numbering, Deep Linking & Back Navigation
*Source code must be formatted with an accessible line gutter where each 1-indexed line has an anchor (`L{number}`), single-line `#L{n}` and inclusive range `#L{start}-L{end}` (`1 <= start <= end`) fragments must scroll to and visually highlight the targeted lines, all source text must be HTML-escaped, and source and source-notice headers must show the file path, metadata (for source views), and a single authenticated `← Documentation` link back to `/?token={session_token}`.*
- **Example 3.1 (Single-line fragment navigation):** Visiting `/source/src/lib.rs?token=...#L25` scrolls to line 25 and visually highlights line 25.
- **Example 3.2 (Line-range fragment navigation):** Visiting `/source/src/lib.rs?token=...#L25-L30` (or changing the hash to `#L25-L30`) scrolls to line 25 and visually highlights lines 25 through 30 inclusive.
- **Example 3.3 (Line clickability):** Clicking line number `42` updates the browser URL hash to `#L42`, allowing easy link copying.
- **Example 3.4 (HTML safety):** A Rust file containing `if a < b && b > c` is escaped to `&lt;` and `&gt;` so no raw HTML is injected into the DOM.
- **Example 3.5 (Return to documentation without JS):** Selecting `← Documentation` on a source view or binary/oversized notice page navigates directly to `/?token={session_token}` and succeeds with HTTP 200.

#### Rule 4: Content Boundaries & Precedence
*Authorized regular non-document files exceeding 2 MB (`2,097,152` bytes) must return HTTP 200 with an oversized-file notice (taking precedence over binary/UTF-8 inspection), and authorized files at or below 2 MB containing NUL bytes or invalid UTF-8 must return HTTP 200 with a binary-file notice.*
- **Example 4.1 (Binary file <= 2 MB):** Linking to a 512 KB compiled `.wasm`, `.png`, or fixture containing NUL bytes or invalid UTF-8 under `/source/fixtures/test.bin` returns HTTP 200 with the message: *"Binary file cannot be displayed as text."*
- **Example 4.2 (Oversized file, including 10 MB binary):** Linking to a 10 MB log or binary database file exceeds the 2 MB (`2,097,152`-byte) limit and returns HTTP 200 with: *"File size (10.0 MB) exceeds maximum supported view limit (2.0 MB)."* without reading beyond the cap or evaluating binary status.

#### Rule 5: Automatic Refresh & Degradation
*Source pages and source-notice pages must participate in live polling over a disjoint `/source-revisions/*` endpoint (preventing collisions with documents under `source/`), must preserve any `#L...` fragment across reloads, and must retain the displayed page without crashing when a viewed file temporarily fails validation or is removed.*
- **Example 5.1 (Live refresh with hash preservation):** While viewing `/source/src/main.rs?token=...#L25`, the user edits `main.rs` on disk and saves. Lens's revision poller detects the change and reloads the page while preserving `#L25`.
- **Example 5.2 (Notice recovery on edit):** While viewing the oversized or binary notice page for `fixtures/data.txt`, the user replaces `fixtures/data.txt` with valid 1 KB UTF-8 text. Live polling detects the revision change and reloads into the rendered source view.
- **Example 5.3 (File deleted or replaced by symlink while open):** If `src/main.rs` is deleted or replaced by a symlink while open in the browser, `/source-revisions/src/main.rs` returns HTTP 404 and the browser retains the currently displayed view cleanly without throwing unhandled errors or reloading into an error loop.
- **Example 5.4 (`source/` directory document collision guard):** A Markdown document `source/guide.md` polls `/revisions/source/guide.md?token=...` and receives its integer document revision without colliding with `/source-revisions/*`.

#### Rule 6: Bounded On-Demand Document Admission
*Only `GET /documents/*` may admit newly created visible, non-symlink `.md`, `.markdown`, or `.puml` files inside the session root; admitted files must be valid UTF-8 without NUL bytes, must not exceed 2 MB (`2,097,152` bytes), and on-demand admissions must not exceed 1,024 documents per session (already-known documents must still resolve after the cap is reached). `GET /revisions/*` must remain strictly read-only and must not admit new documents.*
- **Example 6.1 (Oversized newly created document):** A newly created 3 MB `docs/huge.md` requested on `/documents/docs/huge.md?token=...` returns HTTP 404 (`Document unavailable`) rather than an HTTP 200 notice page.
- **Example 6.2 (Binary or non-UTF-8 newly created document):** A newly created `docs/corrupt.md` containing NUL bytes or invalid UTF-8 requested on `/documents/docs/corrupt.md?token=...` returns HTTP 404 (`Document unavailable`).
- **Example 6.3 (Admission cap reached):** After 1,024 newly created documents have been admitted in a session, requesting a 1,025th new document `/documents/docs/extra-1025.md?token=...` returns HTTP 404, while already-known documents remain accessible.
- **Example 6.4 (Read-only document revision polling):** Requesting `/revisions/docs/unvisited-new.md?token=...` before `/documents/docs/unvisited-new.md` has been viewed returns HTTP 404 without admitting the file.
