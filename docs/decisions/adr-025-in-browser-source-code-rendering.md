---
type: "Architecture Decision"
title: "ADR-025: In-Browser Source Code Rendering and Removal of VS Code Integration"
description: "Renders qualifying repository source files natively in the browser with line numbering and fragment targeting, supports bounded on-demand admission of newly created documents, and entirely removes VS Code integration."
id: "ADR-025"
status: "accepted"
date: "2026-09-21"
tags: [architecture, decision, navigation, source-code, viewer, security]
---

# ADR-025: In-Browser Source Code Rendering and Removal of VS Code Integration

Status: accepted

Date: 2026-09-21

Supersedes [ADR-021: Emit Validated VS Code Source Links](adr-021-validated-vscode-source-links.md). Partially amends [ADR-003](adr-003-document-root-discovery.md), [ADR-007](adr-007-poll-known-document-paths.md), and [ADR-020](adr-020-focused-document-review.md) to allow bounded on-demand admission of newly created Markdown and PlantUML documents under the active session root selected by [ADR-019](adr-019-repository-scoped-target-sessions.md) and a single `← Documentation` back-link on source and source-notice views only.

## Context

Repository documentation frequently references manifests, configuration files, and implementation code. Under [ADR-021](adr-021-validated-vscode-source-links.md), Lens rewrote qualifying relative source links in Markdown documents to external `vscode://file/...` platform URLs.

External editor redirection proved awkward and disruptive in practice:
- Reading documentation is primarily an inspection workflow. Forcing an external desktop application to steal operating-system focus when following an implementation reference breaks reading flow.
- In headless environments, browser-based containers, or setups without VS Code registered with the operating-system URL handler, clicking a source link fails with unhandled browser errors.
- The `(opens in VS Code)` indication cluttered Markdown typography.
- Coupling Lens to an external vendor editor protocol (`vscode://`) compromised Lens's design identity as a self-contained, offline repository viewer.
- In addition, when a document splits into newly created Markdown files after a viewing session starts, a frozen startup document set caused links to those new files to fall through into raw source handling instead of rendering as Markdown.

Lens requires a native, self-contained in-browser source viewing capability plus bounded on-demand admission for newly created supported documents within the session root, with all VS Code integration removed.

## Decision

Lens renders qualifying repository source files directly in the browser under a dedicated loopback route, admits newly created `.md`, `.markdown`, and `.puml` documents within the session root on demand, and removes all VS Code URL generation, custom scheme handling, and editor handoff mechanisms.

### 1. Complete Removal of VS Code Integration

- Lens generates **no** `vscode://` URLs, supports no editor scheme options, and emits no external application handoff markup.
- The `(opens in VS Code)` indicator text and associated `.source-link-indicator` markup and styles are completely removed.
- Vestigial VS Code helpers (such as `vscode_url`, `VSCODE_PATH_ENCODE_SET`, and ambiguous position suffix checks tailored for VS Code's `:line:col` syntax) are excised.
- [ADR-021](adr-021-validated-vscode-source-links.md) and [`UC-06`](../features/markdown-viewing/use-cases.md#uc-06-open-a-referenced-repository-file-in-vs-code) are superseded.

### 2. Markdown Link Rewriting & On-Demand Document Admission

When rendering a Markdown document, Lens rewrites qualifying relative links as follows:

- **Supported Document Precedence & Newly Created Documents:** All authorized, visible, non-symlink `.md`, `.markdown`, and `.puml` files under the session's canonical document root—whether discovered at startup or created after session startup—must resolve to `/documents/{percent-encoded-relative-path}{suffix}` and must never route to `/source/...`.
- **Source File Rewriting:** Other qualifying relative regular-file links rewrite to:

```text
/source/{percent-encoded-relative-path}{suffix}
```

- Target qualification retains the strict security rules of ADR-021: relative candidates must resolve to an existing, readable, visible, non-symbolic regular file within the session's canonical document root.
- Root-crossing, hidden (`.`-prefixed), symbolic, directory, missing, unreadable, and absolute paths remain unauthorized and retain their authored destinations (triggering standard Lens unavailable-document handling upon navigation).
- Supported line-number fragments (`#L<pos>` and `#L<start>-L<end>` where `1 <= start <= end`) are preserved on the `/source/...` destination, while malformed line fragments (e.g. `#L0`, `#Lx`, `#L60-L42`) and query suffixes preserve authored destinations.
- Links render as ordinary in-viewer navigation links without editor annotations.
- **On-Demand Document Admission (Amending ADR-003, ADR-007, and ADR-020):**
  - Only `GET /documents/*document_id` admits newly created documents on demand; `GET /revisions/*document_id` remains strictly read-only on already-known documents (`OC-04`).
  - When `GET /documents/*document_id` receives a request not in the startup map, Lens validates containment under the session's canonical document root (rejecting empty segments, `..` traversal, hidden components, symlinks, and non-regular files), verifies a supported document extension (`.md`, `.markdown`, `.puml`), checks the canonical identifier against already-known documents before checking the per-session admission cap (`1,024` admitted documents), enforces a 2 MB size cap via single-open descriptor validation, serializes concurrent admissions with a dedicated admission lock while keeping normal document reads lock-free, renders Markdown/PlantUML outside any store write lock at the committed index, keys the document store by canonical root-relative identifier to prevent duplicates, and admits the document so it serves HTML and joins automatic refresh.
  - Hidden, symlinked, outside-root, missing, unreadable, binary/non-UTF-8, oversized, cap-exceeded, or non-document targets on `/documents/*document_id` return HTTP 404 (`Document unavailable`).

### 3. Dedicated On-Demand Source Route (`/source/*source_path`)

Lens introduces an authenticated loopback route:

```text
GET /source/*source_path?token={session_token}
```

- **On-Demand Authorization:** Source files are resolved, authorized, and read on demand rather than pre-scanned at startup, preserving fast startup across large repositories.
- **Document Extension Exclusion:** Supported document extensions (`.md`, `.markdown`, `.puml`) are rejected on `/source/*source_path` and `/source-revisions/*source_path` with HTTP 404 (`Document unavailable`); supported documents are served exclusively on `/documents/*document_id`.
- **Path Resolution & Containment:** The route validates the decoded `source_path` (rejecting empty paths, leading/trailing slashes, empty segments `//`, backslashes, NUL bytes, absolute/prefix paths, `.`/`..`/hidden components, symlinks, and non-regular files), opens the regular file once, and verifies its canonical path strictly starts with the session's immutable canonical document root. Valid POSIX filenames containing `:` (authored as `./report:section` or under a directory in Markdown links, or requested as `/source/report:section` / `/source/report%3Asection`) remain supported.
- **Evaluation Precedence & Content Boundaries:**
  1. **Session Authentication (HTTP 401):** Missing or invalid `?token=` returns HTTP 401 before any filesystem check.
  2. **Path Containment & Document-Extension Exclusion (HTTP 404):** Disallowed paths and `.md`/`.markdown`/`.puml` targets return HTTP 404 (`Document unavailable`) without leaking existence or size.
  3. **Size Cap (HTTP 200 Notice):** Files exceeding 2 MB (`2,097,152` bytes) return HTTP 200 with a styled notice indicating the file is too large for browser rendering.
  4. **Encoding & Binary Check (HTTP 200 Notice):** Files containing NUL (`\0`) bytes or invalid UTF-8 return HTTP 200 with a styled notice indicating that binary files cannot be displayed as text.
  5. **Authorized Source View (HTTP 200):** Valid UTF-8 text files at or below 2 MB render in the source view.
- **Session Token Injection:** `inject_capability` automatically appends `?token={session_token}` to emitted `/source/...` links while preserving `#L...` fragments.

### 4. Presentation, Line Numbering & Deep Linking

Source documents are rendered within the standard Lens page layout:
- **Header & Back Link (Amending ADR-020):** Displays the source file's relative path, line count, byte size, and a single `← Documentation` back-link (`href="/?token={session_token}"`) on source and source-notice pages only. Document pages retain ADR-020's focused layout with no catalog, breadcrumb, or navigation chrome.
- **Line Gutter & Semantic Markup:** Code is presented inside a semantic table where each line has a dedicated anchor:
  ```html
  <tr id="L42" class="source-line">
    <td class="line-num"><a href="#L42">42</a></td>
    <td class="line-code">...</td>
  </tr>
  ```
- **HTML Escaping:** All source content is strictly HTML-escaped (`&`, `<`, `>`, `"`, `'`).
- **Target Line & Range Highlighting:** Single-line `#L{n}` targets highlight via CSS `:target` and scroll natively; `#L{start}-L{end}` (`1 <= start <= end`) targets highlight lines `start..=end` with `.source-line-targeted` and scroll `L{start}` into view on load and `hashchange`.

### 5. Automatic Refresh Coexistence

Source views and source-notice views (`TooLarge` / `Binary`) participate in automatic refresh. Each source/notice page emits `data-source-path="{path}"` and `data-source-revision="{revision}"`, and polls a disjoint revision endpoint:

```text
GET /source-revisions/*source_path?token={session_token}
```

The endpoint returns `{mtime_secs}:{mtime_nanos}:{byte_size}` with `Cache-Control: no-store`. Using `/source-revisions/*` avoids any routing collision with `/revisions/*document_id` for documents under a top-level `source/` directory. When the revision changes, the client reloads while preserving any `#L...` fragment. If the file becomes unavailable while open, `/source-revisions/*` returns HTTP 404 and the browser retains the currently displayed page without reloading.

## Consequences

- **Self-Contained Viewer:** Lens operates as a complete repository reader with zero external application dependencies or URL scheme couplings.
- **Seamless Reading Workflow:** Developers move between documentation, newly split documents, and referenced source code inside the same browser session.
- **Environment Agnostic:** Operates reliably in headless environments, containers, and machines without desktop editors.
- **Preserved Security Boundary:** Both `/source/*` and on-demand `/documents/*` strictly enforce containment within the immutable canonical document root, bounded reads (2 MB), and visible non-symlink regular files.
- **Protected Performance:** On-demand resolution avoids scanning non-document trees at startup, keeping startup fast and polling bounded.

## Alternatives Considered

### 1. Optional "Open in VS Code" secondary button
Rejected to keep Lens a pure, self-contained viewer with zero external editor ties.

### 2. Pre-scan all repository source files at startup
Rejected because scanning large build or dependency trees slows startup and needlessly pollutes memory.

### 3. Full server-side syntax highlighting via `syntect`
Rejected to avoid binary bloat, compile-time overhead, and theme maintenance while semantic line numbers and fragment targeting meet inspection needs directly.

## Trace

- Proposal: [`PROP-IN-BROWSER-SOURCE-RENDERING`](../proposals/in-browser-source-code-rendering.md)
- Use case: [`UC-12`](../features/markdown-viewing/use-cases.md#uc-12-view-a-referenced-source-code-file-in-the-browser)
- System sequence: [`SSD-08`](../features/markdown-viewing/ssd-07-view-source-file.md)
- Contract: [`OC-08`](../features/markdown-viewing/oc-07-request-source-document.md)
- Technical design: [`source-rendering-technical-design.md`](../features/markdown-viewing/source-rendering-technical-design.md)
- Construction tasks: [`c10-source-code-rendering-tasks.md`](../iterations/c10-source-code-rendering-tasks.md) (`C20`)
