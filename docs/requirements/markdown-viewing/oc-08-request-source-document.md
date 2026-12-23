---
type: "Operation Contract"
title: "OC-08: Request Source Document"
description: "Specifies authentication, authorization, containment, encoding, markup, and refresh guarantees for request_source and request_source_revision with zero external editor dependencies."
id: "OC-08"
operation: "request_source(source_path)"
traces: [UC-12, SSD-08]
status: "implemented"
tags: [analysis, operation-contract, source-code, viewer]
---

# OC-08: Request Source Document

Operation: `request_source(source_path)`

Cross References: `UC-12`, [SSD-08](ssd-08-view-source-file.md), and [ADR-025](../../decisions/adr-025-in-browser-source-code-rendering.md)

Scope: Lens

## Preconditions

- A Lens viewing session is active with an immutable canonical document root and a valid session token.
- The incoming HTTP request includes a valid session token in the query string (`?token=...`).

## Evaluation Precedence

1. **Session Authentication:** Missing or invalid `?token=` returns HTTP 401 (`Unauthorized`) before any filesystem inspection.
2. **Path Containment & Document Exclusion:** Unauthorized paths or supported document extensions (`.md`, `.markdown`, `.puml`) return HTTP 404 (`Document unavailable`) without exposing file existence or size.
3. **Size Boundary:** Authorized non-document regular files strictly greater than 2,097,152 bytes (2 MB) return HTTP 200 with an oversized-file notice (prior to reading full content or checking binary/UTF-8 bytes).
4. **Encoding & Binary Check:** Authorized files at or below 2,097,152 bytes containing NUL (`\0`) bytes or invalid UTF-8 return HTTP 200 with a binary-file notice.
5. **Authorized Source Render:** Valid UTF-8 text files at or below 2,097,152 bytes return HTTP 200 with the rendered line-numbered source page.

## Postconditions on an Authorized, Valid Source File

- **Filesystem Containment:** The decoded relative path `source_path` contains no empty segments (`//`), backslashes, NUL bytes, absolute/prefix paths, `..` traversal, `.` segments, hidden components, or symbolic links. Valid POSIX filenames containing `:` (e.g. `report:section`) are permitted.
- **Regular File Validation:** The resolved file exists, is a regular file (not a directory, symlink, FIFO, or device), and is readable by the Lens process via single-open descriptor validation. Its canonicalized absolute path begins with the session's canonical document root and its extension is not `.md`, `.markdown`, or `.puml`.
- **Link Routing Precedence:** Markdown link rewriting routes qualifying supported document extensions (`.md`, `.markdown`, `.puml`)—including files created after session startup—to `/documents/...` rather than `/source/...`.
- **Markup Guarantees:**
  - The returned response has HTTP status 200 and Content-Type `text/html; charset=utf-8` with `Content-Security-Policy` and `Referrer-Policy: no-referrer`.
  - Every line of source code is HTML-escaped (`&`, `<`, `>`, `"`, `'`).
  - Each line is enclosed within `<tr id="L{line_number}" class="source-line">` (1-indexed), with `<td class="line-num"><a href="#L{line_number}">{line_number}</a></td>` and `<td class="line-code">...</td>`.
  - Single-line `#L{n}` and inclusive range `#L{start}-L{end}` (`1 <= start <= end`) fragments scroll to and highlight the targeted lines (via CSS `:target` and `.source-line-targeted`).
  - The document header renders the file's repository-relative path, total line count, byte size, and a `← Documentation` back-link targeting `/?token={session_token}`.
  - No editor URLs, `vscode://` links, or external protocol calls are emitted.
  - The `<main>` root carries `data-source-path="{source_path}"` and `data-source-revision="{revision}"` to enable client-side live refresh.

## Postconditions on Disallowed or Unavailable Targets

- If the session token is missing or invalid, Lens returns HTTP 401 (`Unauthorized`).
- If the path targets a `.md`/`.markdown`/`.puml` document, a non-existent file, an unreadable file, a directory, a special file (FIFO/socket/device), a symlink, a hidden path, or traverses outside the session root, Lens returns HTTP 404 with the standard Lens document unavailable page.
- If the target file exceeds 2 MB (`2,097,152` bytes), Lens returns HTTP 200 with an informative notice page (`data-source-path`, atomic `data-source-revision`, `data-session-token`, and `<a href="/?token={session_token}">← Documentation</a>` included) stating that the file exceeds the 2.0 MB view limit.
- If the target file is `<= 2 MB` and contains NUL bytes or non-UTF-8 bytes, Lens returns HTTP 200 with an informative notice page (`data-source-path`, atomic `data-source-revision`, `data-session-token`, and `<a href="/?token={session_token}">← Documentation</a>` included) stating that binary files cannot be displayed as text.

## Refresh Guarantees

- A companion operation `request_source_revision(source_path)` is served at the disjoint endpoint `GET /source-revisions/*source_path?token=...` (avoiding collision with `/revisions/*document_id` for documents under `source/`), enforcing the same `.md`/`.markdown`/`.puml` exclusion and single-open regular-file readability validation as `request_source`.
- It returns a revision token derived from file modification timestamp (nanosecond precision, defaulting cleanly if pre-epoch) and byte length (`{mtime_secs}:{mtime_nanos}:{byte_size}`) with `Cache-Control: no-store`.
- If the file on disk changes (including transitioning between oversized/binary notice and valid UTF-8 source), the client detects the new revision and reloads the view, retaining any `#L...` hash. If the file becomes unavailable (deleted/symlinked/unreadable), `/source-revisions/*` returns HTTP 404 and the client retains the displayed view.
