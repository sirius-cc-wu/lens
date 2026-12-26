---
type: "Release Notes"
title: "Pending Lens Release Notes"
description: "Records user-visible changes awaiting the next Lens release."
status: "draft"
tags: [release]
---

# Pending Lens Release Notes

## v0.4.0

### Live Spec & PR Review Workbench (`lens review` & `lens review export`)

- **Local loopback workbench (`lens review [PATH] [--base REF]`):** Docs-first changed-file sidebar (**Specs & Docs** above **Code & Tests**), native Markdown/KaTeX/Mermaid/PlantUML rendering, standalone `.puml` `Diagram`/`Source` tabs, line-numbered source views, and per-section `Reviewed`/`Updated` tracking.
- **Non-disruptive live updates & branch-switch safety:** SSE `worktree_updated` sticky banner with **Apply & Stay Here** preserving scroll position, active section/`#L` line, open `<details>`, and unsaved draft text; mid-session branch switches freeze writes until **Switch Review Context** reloads.
- **Anchored comments & offline export (`Draft` → `Published`):** Create `Blocker`/`Question`/`Nit` notes on Markdown sections, single/ranged source lines, or files. Only `Published` comments export via the **Export Review for Agent** modal or offline `lens review export [--markdown | --json]` (`schema_version: 1`). Invalidated anchors remain visible in **Orphaned Comments**.
- **Zero repo pollution & security:** Stores owner-private (`0700`/`0600`) atomic JSON strictly outside repositories (`LENS_STATE_DIR` → `$XDG_STATE_HOME/lens/review` → `$HOME/.local/state/lens/review`), enforces single-open `O_NOFOLLOW` containment with uniform `HTTP 404` and constant-time token auth on every route/asset/SSE stream, and runs over additive `ProtocolVersion(1)` IPC. See [ADR-029](decisions/adr-029-review-workbench-boundaries.md).

### Breaking Change: Unix-Only Platform Scope

- Drops native Windows support; scopes Lens to Unix platforms (Linux, WSL, and macOS), outputs authenticated loopback URLs directly to stdout, and standardizes Unix release archive packaging. See [ADR-028](decisions/adr-028-unix-only-platform-scope.md).

### Reliability, Verification & UI Fixes

- Fixed the concurrent `lens stop` stale-socket unlink race and exited immediately on shutdown when no connections remain active.
- Added an inline empty favicon (`<link rel="icon" href="data:,">`) to eliminate unauthenticated `/favicon.ico` `401` errors, eliminated the `Switch Review Context` transient `409` SSE race, and improved sidebar path wrapping (`<wbr>` at `/` boundaries).
- Added the agent-drivable verification harness (`scripts/verify-lens.mjs`, `npm run verify:harness`) and Glass Surface Map (`docs/ui/surface-map/`).

## Offline Mathematical Formula Rendering (KaTeX)

Lens now renders mathematical formulas offline using native `pulldown-cmark` math event mapping and bundled KaTeX 0.16.22 assets.

- **Inline & Display Math**: `$inline$` and `$$display$$` syntax natively parsed and rendered as phrasing-safe containers (`<span class="math-inline">` and `<span class="math-display">`).
- **Fenced Math Blocks**: ````math code blocks render directly as display mathematics.
- **Offline Self-Contained Assets**: KaTeX JavaScript, CSS, and inlined WOFF2 font assets are embedded and served directly over authenticated loopback routes with zero external network requests.
- **Sandboxed Execution & Phrasing Error Fallbacks**: Client-side formula evaluation operates under restrictive Content Security Policy (`font-src 'self' data:`, `default-src 'self'`). Parse and layout errors display inline without breaking document flow or leaking unescaped HTML.
- **Graceful Degradation**: Documents remain readable with raw LaTeX source when JavaScript is disabled or KaTeX assets are unavailable.

See [ADR-027](decisions/adr-027-native-parser-math-pulldown-cmark-013.md), the [Math Rendering Specification](architecture/markdown-viewing/math-rendering.md), and the C19 Construction Tasks (archived in git history).

## Changed: Lens Commands Return After Opening a View

An ordinary `lens [TARGET]` command now starts or reuses one background Lens
process for the current operating-system user. The command waits for a new
loopback viewing session to become ready, attempts the browser handoff, prints
the ready URL, and returns to the terminal. A later command opens another
isolated view alongside every existing view instead of requiring a second
terminal.

Every accepted command still receives a fresh listener, fixed document set,
scope, source-link boundary, and PlantUML server selection. Target and scope
errors return through the CLI without opening a browser tab. A browser-launch
failure prints the manual URL without stopping the accepted session. If the
background process stops, its URLs stop; the next command starts a replacement
and recovers a stale endpoint automatically.

This changes the CLI process-lifetime contract: `lens` no longer remains in the
foreground until Ctrl-C, and stopping the short-lived client does not stop its
view. Scripts that treated the ordinary command as a foreground server should
instead use the returned URL and account for the per-user background process.
The Rust `lens::serve(MarkdownTarget)` entry point retains its foreground,
browser-launch, and Ctrl-C behavior for library callers.

The command channel is a bounded, versioned per-user Unix-domain socket on
Linux and macOS or an access-controlled named pipe on Windows; it is not an
HTTP route. See the [background-view guidance](../README.md#background-views),
[ADR-022](decisions/adr-022-per-user-background-service.md), and the
C16 transition record (archived in git history).

## Open Repository File Links in VS Code

Relative links to existing visible regular files inside the viewing session's
fixed document root now open their canonical local path through VS Code's
stable `vscode:` URL handler. Generated links visibly state
**(opens in VS Code)** and correctly encode spaces and non-ASCII path text.

Known Markdown and PlantUML documents continue to open inside Lens. Hidden,
symbolic, missing, directory, absolute, and out-of-root targets receive no
generated editor URL. Lens adds no source-content route and launches no editor
process.

VS Code remains optional, and a browser may request confirmation before opening
it. The separate `vscode-insiders:` scheme is not selected automatically. See
the [README source-link guidance](../README.md#vs-code-source-links),
[ADR-021](decisions/adr-021-validated-vscode-source-links.md), and the
C9 transition record (archived in git history).

## Changed: Select Documents Before Starting Lens

Lens document pages now dedicate their width to the selected Markdown document
or PlantUML diagram. The discovered-document catalog, identifier search,
pagination, current-result marker, **Hide documents** / **Show documents**
control, and tab-local pane visibility state have been removed.

Coding agents and command-line tools now perform generic document discovery and
selection before Lens starts:

```bash
lens docs/features/markdown-viewing/use-cases.md
lens "$(fd --type file --full-path '<file-pattern>' .)"
```

The optional `fd` example uses POSIX-shell command substitution and must produce
exactly one path. Lens does not install, invoke, or require `fd`; literal paths,
`find`, `rg`, fuzzy finders, shell completion, and other selectors remain valid.

This is a user-interface compatibility change. Unlinked documents are no
longer visible through an in-browser catalog and require a new direct Lens
invocation or a known URL during the active session. Authored Markdown links,
browser history, direct Markdown and PlantUML targets, repository and target
scope, automatic refresh, and known document routes remain unchanged. Former
`query` and `page` parameters are ignored for known routes.

See [ADR-020](decisions/adr-020-focused-document-review.md),
R2 construction evidence (archived in git history),
R3 transition evidence (archived in git history),
and the [focused review checks](release-readiness.md#focused-review-checks).

## Breaking: One PlantUML Server per Viewing Session

Lens now has one server-based PlantUML rendering path. The command-line
`--renderer public|local|disabled` option has been removed, and passing any
`--renderer` form is an unknown-argument error.

The equivalent startup commands are:

```text
lens --renderer public docs    -> lens docs
lens --renderer local docs     -> LENS_PLANTUML_SERVER=<server> lens docs
lens --renderer disabled docs  -> no startup-time equivalent
```

Users who previously selected `local` should run or choose a private PlantUML
server and set `LENS_PLANTUML_SERVER` to its base URL. Lens uses
`https://www.plantuml.com/plantuml` when that variable is missing, blank, or
whitespace-only. A configured server failure is shown in the document and
never falls back to the public server.

The exported Rust `RendererMode` type has also been removed. Library callers
must change `serve(target, renderer_mode)` to `serve(target)`.

Per-diagram source visibility and retry remain available after a server
failure. The in-page rendering-disable control and `/renderer/disable` route
have been removed.

See the [README migration guidance](../README.md#plantuml), the
[accepted server decision](decisions/adr-017-session-plantuml-server.md), and the
C7 construction record (archived in git history).
