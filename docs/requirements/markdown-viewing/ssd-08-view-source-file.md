---
type: "System Sequence Diagram"
title: "SSD-08: View a Referenced Repository Source File"
description: "Shows Lens returning an in-browser source document route and rendering line-numbered source code with zero external editor dependencies."
id: "SSD-08"
use_case: "UC-12"
scenario: "Render and view a qualifying repository source file inside Lens."
status: "implemented"
tags: [analysis, ssd, source-code, viewer]
---

# SSD-08: View a Referenced Repository Source File

Use case: `UC-12`

Scenario: The developer requests a known Markdown document containing a relative link to a repository source file, selects the link, and views the source code directly within Lens.

## Actors

- Developer or technical writer
- Operating system browser
- Lens Viewer Loopback Service
- Filesystem (session document root)

## System Events

```text
Developer             Browser                      Lens Loopback                    Filesystem
    │                    │                               │                              │
    │ 1. Click source    │                               │                              │
    │    link in doc     │                               │                              │
    │───────────────────>│                               │                              │
    │                    │ 2. GET /source/{path}?token   │                              │
    │                    │──────────────────────────────>│                              │
    │                    │                               │ 3. Validate token, path,     │
    │                    │                               │    non-doc ext, containment  │
    │                    │                               │─────────────────────────────>│
    │                    │                               │ 4. Single-open FD, check     │
    │                    │                               │    size <= 2MB, UTF-8 text   │
    │                    │                               │<─────────────────────────────│
    │                    │                               │                              │
    │                    │                               │ 5. Render source or notice   │
    │                    │                               │    HTML + atomic revision    │
    │                    │                               │                              │
    │                    │ 6. HTTP 200 (HTML with lines, │                              │
    │                    │    gutter & line anchors)     │                              │
    │                    │<──────────────────────────────│                              │
    │                    │                               │                              │
    │ 7. View code,      │                               │                              │
    │    scroll to #L42  │                               │                              │
    │    (or #L42-L60)   │                               │                              │
    │<───────────────────│                               │                              │
```

## Discovered System Operations

- `request_source(source_path)`: Validates session authentication, resolves an on-demand non-document relative path against the fixed session root, enforces filesystem containment via single-open descriptor validation, checks `<= 2 MB` and UTF-8/non-NUL content boundaries, and returns a styled HTML page with line numbers, anchors, and `data-source-path`/`data-source-revision`.
- `request_source_revision(source_path)`: Polls `GET /source-revisions/{path}?token=...` for `{mtime_secs}:{mtime_nanos}:{byte_size}` to trigger client-side auto-refresh when changes are detected.

## Extensions & Failure Cases

- **Authentication Failure:** Missing or invalid `?token=` returns HTTP 401 before inspecting the filesystem.
- **Containment, Extension, or Access Failure:** If the requested path targets a `.md`/`.markdown`/`.puml` document, escapes the document root, targets a hidden entry, targets a symlink or non-regular file, or is missing/unreadable, Lens returns HTTP 404 with the standard document unavailable guidance.
- **Oversized Content (> 2 MB):** If an authorized non-document file exceeds 2,097,152 bytes, Lens returns HTTP 200 with a diagnostic notice reporting the file size and the 2.0 MB limit without reading full content or evaluating binary status.
- **Binary Content (<= 2 MB):** If an authorized file at or below 2 MB contains NUL bytes or non-UTF-8 bytes, Lens returns HTTP 200 with a diagnostic notice explaining that binary assets cannot be displayed as text.
