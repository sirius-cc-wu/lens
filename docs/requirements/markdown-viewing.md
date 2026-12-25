---
type: "Use Case Model"
title: "FEAT-01: View Markdown with PlantUML"
description: "Defines the actors, goals, scenarios, and failure behavior for viewing Markdown and PlantUML documents with Lens."
id: "FEAT-01"
status: "implemented"
scope: "Lens"
tags: [requirements, use-case]
---

# FEAT-01: View Markdown with PlantUML

Status: implemented and refined through C9

## Actors

| Actor | Goal |
|---|---|
| Developer or technical writer | Read repository documentation and inspect referenced repository files directly in the Lens browser viewer. |
| PlantUML server | Converts PlantUML source into an image at the server destination fixed when a viewing session starts. |
| Operating system browser | Displays the local Lens view, rendered Markdown/PlantUML documents, and in-browser source views. |

## Use-Case List

| ID | Use case | Priority |
|---|---|---|
| `UC-01` | View a Markdown file with PlantUML blocks | High |
| `UC-02` | View repository documentation from the current directory | High |
| `UC-03` | View documentation from a directory argument | High |
| `UC-04` | Navigate between discovered Markdown documents | Medium |
| `UC-05` | Receive a target-resolution or rendering failure | High |
| `UC-06` | Open a referenced repository file in VS Code | High |
| `UC-10` | View a standalone PlantUML file | Medium |
| `UC-11` | View a Mermaid diagram in a standalone SVG page | Medium |
| `UC-12` | View a referenced source code file in the browser | High |

Inception detailed `UC-01` to validate initial scope without prematurely
specifying the entire product. E2 adds the document-root and navigation detail
for `UC-02` through `UC-04`; ADR-004 deferred `UC-06` from V1, and D5 refines
it as a post-V1 editor handoff. PR 16 added client-side Mermaid diagram
rendering, and `UC-11` specifies viewing rendered Mermaid diagrams in a
standalone scalable SVG page. ADR-025 and `UC-12` supersede `UC-06` to render
qualifying source files directly in the browser and remove all VS Code
integration.

## UC-01: View a Markdown File with PlantUML Blocks

Primary actor: Developer or technical writer

Goal: Read a selected Markdown file and its diagrams in a browser without
Obsidian.

Preconditions:

- The user can execute `lens`.
- The supplied target is a readable Markdown file.
- A supported browser is available.

Trigger: The user runs `lens <markdown-file>`, optionally with
`LENS_PLANTUML_SERVER` set in the process environment.

Main success scenario:

1. Lens validates and resolves the file target.
2. Lens selects one PlantUML server for the viewing session and starts a local
   browser-facing session for the target.
3. Lens prints the session's authenticated loopback URL directly to `stdout`.
4. Lens parses the Markdown document.
5. Lens recognizes each fenced block labeled `plantuml`.
6. Lens renders the Markdown and requests each valid PlantUML block from the
   selected server.
7. The user reads the document and diagrams in the browser.

Extensions:

- 1a. If the target is missing, unreadable, or not a supported Markdown file,
  Lens exits with an actionable error and does not start a browser session.
- 1b. If the user passes `--renderer`, Lens reports an unknown argument and
  creates no viewing session.
- 2a. If `LENS_PLANTUML_SERVER` is unset or becomes empty after trimming
  surrounding whitespace and trailing `/` characters, Lens selects
  `https://www.plantuml.com/plantuml`.
- 2b. If the normalized `LENS_PLANTUML_SERVER` value is non-empty, Lens selects
  that base URL for every diagram request in the viewing session.
- 3a. Lens does not spawn an OS-specific browser launcher; the user opens the
  printed loopback URL directly in a browser.
- 5a. Fenced blocks in other languages remain code blocks.
- 6a. If a PlantUML block is invalid or the selected server is unavailable,
  invalid, or rejects the request, Lens keeps
  the source visible and shows an error associated with that block. One failed
  diagram does not prevent the rest of the document from rendering, and Lens
  does not retry through the default server.
- 6b. The document identifies server-based PlantUML rendering without exposing
  the configured server URL. After one diagram fails, the user can retry only
  that diagram without changing its source or server selection.

Postconditions:

- A local browser view exists for the selected Markdown document.
- The original file remains unchanged.
- The user can identify any diagrams that were not rendered and why.
- The user can identify diagrams that use the session-fixed PlantUML server
  path without learning or changing its configured URL through the browser.

E1 scope: The executable slice accepts a direct `.md` or `.markdown` file
target. Directory and current-directory targets remain work for `UC-02` and
`UC-03`.

## UC-02 and UC-03: Open a Document Root

Primary actor: Developer or technical writer

Goal: Open Markdown documentation and standalone PlantUML files from the
current directory, a directory argument, or a supported file argument.

Trigger: The user runs `lens`, `lens <directory>`, `lens <markdown-file>`, or
`lens <plantuml-file>`, optionally with `--scope repository|target`.

Main success scenario:

1. In the default repository scope, Lens resolves the document root to the
   nearest recognized repository containing the current directory, directory
   target, or supported file target.
2. Lens identifies Markdown documents and `.puml` files within the document
   root.
3. Lens selects the explicitly named file or uses the selected directory as an
   initial-selection anchor, preferring its root `README`, its `docs/index`, or
   its first discovered document.
4. Lens opens a local viewing session for the document root.
5. The user reads the initial document in the browser.

Extensions:

- 1a. If the target is missing, unreadable, hidden, a symbolic link, or neither
  a directory nor a supported document, Lens reports an actionable error
  and starts no viewing session.
- 1b. If the target is inside nested repositories or a Git submodule, Lens uses
  the nearest enclosing repository root.
- 1c. If no recognized repository contains the target, Lens uses the selected
  directory or current directory, or a supported file's parent.
- 1d. With `--scope target`, Lens uses the selected directory or current
  directory, or a supported file's parent, without repository recognition.
- 1e. If repository scope would place the selected target below a hidden
  repository-relative entry, Lens rejects the target because discovery cannot
  admit its initial-selection anchor.
- 3a. If a repository-scoped selected directory contains no supported
  document, Lens falls back to the repository root's `README`, `docs/index`, or
  first discovered document.
- 2a. If the document root has no Markdown or PlantUML documents, Lens reports an
  actionable error and starts no viewing session.

Special requirements:

- The document root and discovered documents are canonical paths.
- Symbolic links found during document discovery are excluded.
- Hidden files and directories found during document discovery are excluded.
- A direct hidden or symbolic-link target is rejected before document discovery.
- Lens recognizes a repository root without invoking Git. The nearest
  canonical ancestor containing a non-symbolic-link `.git` directory or a
  regular `.git` file establishes the root.
- A `.git` symbolic link does not establish a repository root.
- A direct Markdown or `.puml` file remains the initial document, and a
  directory remains the initial-selection anchor, when the repository root is
  broader than the target.
- `--scope target` preserves an explicit narrow session for privacy,
  compatibility, or reduced discovery work.
- On-demand admission within the fixed session root allows visible,
  non-symlink `.md`, `.markdown`, and `.puml` files created after session
  startup (up to 2 MB and 1,024 admitted documents per session) to be routed to
  `/documents/...` and admitted via `GET /documents/*` without rescanning
  arbitrary repository files or exposing hidden, symlinked, or out-of-root
  paths.

## UC-10: View a Standalone PlantUML File

Primary actor: Developer or technical writer

Goal: Open a visible `.puml` file directly or select one from the authorized
document set without treating arbitrary source files as viewable documents.

Main success scenario:

1. The user opens a `.puml` target or selects a discovered `.puml` identifier.
2. Lens reads the already authorized source and represents it as one diagram.
3. Lens uses the session-fixed PlantUML server and retains the source fallback.
4. The user reads the rendered diagram or its visible source fallback.

Extensions:

- 1a. A hidden, symbolic-link, out-of-root, or non-`.puml` source file is not
  added to the document set or made reachable by a browser route.
- 3a. If rendering fails, Lens keeps the original standalone PlantUML source
  readable and offers the per-diagram retry control.

## UC-04: Navigate Between Discovered Markdown Documents

Primary actor: Developer or technical writer

Goal: Follow a Markdown link to another discovered document without allowing
the link to read files outside the document root.

Preconditions:

- Lens has an active viewing session with a discovered document set.

Main success scenario:

1. The user follows a link in the current document.
2. Lens identifies whether the link targets a discovered Markdown document.
3. Lens displays the target document and its diagrams.

Extensions:

- `2a`. If the link target is not a known or newly authorized visible
  `.md`/`.markdown`/`.puml` document inside the session root, Lens returns a
  Lens-owned 404 guidance page. It never exposes hidden, symlinked,
  out-of-root, or arbitrary non-document files under `/documents/...`.
- 2b. External links and same-document fragment links retain their standard
  browser behavior.

Special requirements:

- Document routes admit only discovered documents and authorized visible,
  non-symlink `.md`/`.markdown`/`.puml` files inside the session root (`<= 2 MB`,
  capped at 1,024 on-demand admissions). Link URLs must not expose arbitrary
  filesystem paths or renderer URLs.

## UC-06: Open a Referenced Repository File in VS Code

Primary actor: Developer or technical writer

Goal: Move from repository documentation to a referenced implementation file
in VS Code without making that file available through Lens.

Preconditions:

- Lens has an active viewing session with a fixed canonical document root.
- The displayed Markdown contains a relative link to an existing visible
  regular file inside that root.
- VS Code is installed and registered as the operating system handler for the
  `vscode:` URL scheme.

Main success scenario:

1. The user reads a Lens document containing a relative source-file link.
2. Lens verifies the target against the viewing session's fixed root and
   presents the link with an indication that it opens in VS Code.
3. The user follows the source-file link.
4. The browser asks the operating system to open the generated `vscode:` URL.
5. VS Code opens the referenced file at its canonical absolute path and, when
   the authored link contains a supported line number, places the cursor at
   that line.

Extensions:

- 2a. If the target is a discovered Markdown or PlantUML document, Lens keeps
  its existing in-browser document navigation.
- 2b. If the target is missing, unreadable, hidden, symbolic, a directory,
  absolute, outside the fixed root, or has a path ending in a colon and number
  (an ambiguous VS Code position suffix), Lens preserves its existing
  unavailable-document behavior and generates no editor URL.
- 2c. External URLs, email links, authored `vscode:` URLs, and same-document
  fragments keep their authored browser behavior; Lens neither validates nor
  endorses them.
- 4a. The browser may ask the user to confirm that an external application
  should open.
- 5a. If no application handles `vscode:`, the browser reports the failure and
  the Lens page remains usable.

Special requirements:

- Lens derives the target only while rendering an already authorized
  document. No browser request supplies a filesystem path.
- The generated URL contains the percent-encoded canonical path. A
  `#L<positive-line-number>` fragment is translated to VS Code's
  `:line:column` syntax with column 1. Lens copies no authored query or other
  fragment into the generated URL.
- Rendering, automatic refresh, prefetching, and pointer hover do not launch
  VS Code. Only the user's link selection can trigger the browser handoff.
- The indication that a source link opens VS Code is both visible and part of
  the link's accessible name.
- VS Code remains optional. Its absence cannot prevent Lens from starting,
  rendering, refreshing, or serving the current document.

## UC-11: View a Mermaid Diagram in a Standalone SVG Page

Primary actor: Developer or technical writer

Goal: Open a rendered Mermaid diagram in a dedicated browser tab as a standalone,
scalable SVG document, enabling dynamic resizing, zooming, and clear inspection
free from Markdown reading-column width constraints.

Preconditions:

- Lens has an active viewing session displaying an authorized Markdown document.
- The document contains at least one fenced Mermaid block (` ```mermaid `).
- The Mermaid diagram has been successfully rendered in the browser.

Trigger: The user activates the "Open SVG" control associated with a rendered
Mermaid diagram.

Main success scenario:

1. The user reads a Markdown document containing a rendered Mermaid diagram.
2. Lens presents an accessible "Open SVG" control on the rendered diagram
   figure.
3. The user activates the "Open SVG" control.
4. The browser opens a new browser tab displaying the diagram as a standalone
   SVG document (`image/svg+xml`).
5. The standalone SVG is unconstrained by the document article column width,
   scaling to fit the new viewport with full vector fidelity.
6. The user resizes the browser window or applies native browser zoom to
   inspect fine diagram details legibly.
7. The user may natively save or copy the SVG asset using standard browser
   controls.
8. The original Markdown document remains open, interactive, and at its
   current scroll position in the primary browser tab.

Extensions:

- 1a. If a Mermaid block contains invalid syntax or fails to render, Lens
  displays the diagram error message and source disclosure, and suppresses the
  "Open SVG" control.
- 1b. While a Mermaid diagram is being rendered or awaiting client
  initialization, the "Open SVG" control remains hidden so the user cannot
  navigate to an unrendered or empty diagram.
- 3a. If the document contains multiple Mermaid diagrams, each rendered diagram
  provides its own independent "Open SVG" control opening only that specific
  diagram.
- 4a. If the user closes the standalone SVG tab, the main document tab and Lens
  session continue running without interruption.
- 4b. If the browser's native image viewer uses a dark or contrasting canvas
  theme, the standalone SVG provides sufficient background contrast so that
  diagram elements and text remain legible.
- 8a. If the source Markdown file is modified and saved, automatic refresh
  updates the rendered diagram in the document tab and updates the "Open SVG"
  target for subsequent activations; an existing open standalone tab retains
  its opened snapshot without error.

Special requirements:

- Standalone viewing operates completely offline with zero external network
  dependencies or remote service calls.
- Activating "Open SVG" opens in a new browsing context (`_blank`) via a
  standard user gesture without triggering browser popup blockers.
- The standalone SVG must not be constrained by inline `max-width` caps or fixed
  column widths, allowing users to freely expand the diagram across high-resolution
  or multi-monitor displays.
- Standalone diagram viewing does not alter session authorization, expose
  arbitrary filesystem paths, or leak session tokens into external contexts.

## UC-12: View a Referenced Source Code File in the Browser

Primary actor: Developer or technical writer

Goal: Inspect a referenced repository source file in the browser without switching applications or requiring an external editor.

Preconditions:
- A Lens viewing session is active.
- The user is viewing a rendered Markdown document that contains a relative link to an existing regular file inside the session root.

Trigger: The user clicks the source-file link.

Main success scenario:
1. The browser requests `/source/{percent-encoded-path}?token={token}`.
2. Lens validates the session token, rejects `.md`/`.markdown`/`.puml` extensions, and verifies that the path is inside the document root, non-hidden, non-symlink, and a regular readable file.
3. Lens verifies the file size is <= 2 MB and that content is valid UTF-8 with no NUL bytes.
4. Lens renders the source code page with line numbers and anchor targets (`#L{n}` / `#L{start}-L{end}`), with zero external editor links.
5. The browser displays the source code and scrolls to and highlights the specified line or line range if present.

Extensions:
- 2a. If the path targets a `.md`/`.markdown`/`.puml` file, escapes the root, is hidden, missing, unreadable, or is a symlink or directory, Lens returns HTTP 404 (`Document unavailable`).
- 3a. If the file exceeds 2 MB, Lens displays an oversized file notice.
- 3b. If the file is binary (`<= 2 MB`), Lens displays a binary file notice.

## Open Questions

- Which Markdown extensions and filenames are in scope?
- Must the viewer work in a browser that is already running, headless
  environments, or remote development containers?

## Design Views and Specifications

- [Source code in-browser rendering requirements](markdown-viewing/source-rendering.md) (`UC-12`)
- [Source code in-browser rendering technical design](../architecture/markdown-viewing/source-rendering.md)
- [Request source document operation contract](markdown-viewing/oc-08-request-source-document.md) (`OC-08`)
- [Mermaid standalone SVG view requirements](markdown-viewing/mermaid-svg.md) (`UC-11`)
- [Mermaid standalone SVG view technical design](../architecture/markdown-viewing/mermaid-svg.md)
- [Client-side Mermaid diagram rendering specification](../architecture/markdown-viewing/mermaid-rendering.md)
- [Diagram request operation contract](markdown-viewing/oc-05-request-diagram.md) (`OC-05`)
- [V1 component, realization, and Rust type diagrams](../architecture/markdown-viewing.md) (`CMP-01`,
  `RZ-01`, and `DCD-01`)
- [Server-only PlantUML rendering design](../architecture/markdown-viewing/server-rendering.md) (`RZ-05`
  and `DCD-04`)
- Validated source-link handoff design (superseded by ADR-025) (`RZ-06` and
  `DCD-05`)
