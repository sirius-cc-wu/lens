---
type: "Glossary"
title: "Lens Glossary"
description: "Defines the project-specific vocabulary used in Lens requirements, design, implementation, and verification artifacts."
status: "stable"
tags: [reference, glossary]
---

# Glossary

| Term | Meaning |
|---|---|
| Lens | The standalone CLI and its local browser viewer. |
| Lens client | The short-lived part of an ordinary `lens` invocation that submits one open request, prints the ready loopback URL, reports immediate failures, and returns control to the terminal. |
| Background Lens service | The per-user Lens process that accepts client requests and keeps one or more isolated viewing sessions available after the invoking clients exit. |
| Target | The optional supported file or directory argument passed to `lens`; when omitted, the current working directory is the target. |
| Document root | The canonical directory Lens authorizes for one viewing session. By default it is the nearest recognized repository containing the target, with the selected directory or file parent as the fallback outside a repository. |
| Target scope | The explicit narrow scope selected with `--scope target`; it authorizes only the selected directory, current directory, or selected file's parent instead of broadening to a repository. |
| Document set | The Markdown and standalone `.puml` documents Lens discovers inside a document root and may serve during one viewing session. |
| Document revision | A session-local, monotonically increasing number for one known document. Lens advances it only after successfully rendering changed saved contents. |
| Viewing session | One isolated local loopback browser context with a canonical document root, fixed discovered document set, target scope, source-link rules, and PlantUML server selection. One background Lens service may host several viewing sessions without merging their authority. |
| Browser session | The local HTTP session Lens starts for a resolved target; the user opens its printed URL in a browser. |
| Markdown document | A supported text file whose content Lens renders as Markdown. The supported extensions are not yet finalized. |
| PlantUML block | A fenced Markdown code block labeled `plantuml` whose contents describe a PlantUML diagram. |
| Standalone PlantUML file | A visible `.puml` file in the document set that Lens represents as one diagram with the same server-rendering, source-fallback, and retry behavior as an embedded block. |
| PlantUML server | A network service that converts PlantUML source into an image. Lens fixes one server base URL when a viewing session starts, using `LENS_PLANTUML_SERVER` when its normalized value is non-empty and the public default otherwise. |
| Rendering path status | The document-page message identifying server-based PlantUML rendering without exposing the configured server URL. |
| Loopback address | A network address reachable only from the same machine, such as `127.0.0.1`; Lens should use it for its browser session by default. |
| Review workbench | The `lens review` local browser interface for inspecting changed Markdown specs, diagrams, and source code in one Git worktree. _Avoid:_ PR viewer. |
| Worktree | A local Git working tree checkout inspected by Lens without modifying its files or `.git/`. _Avoid:_ repo clone. |
| Base | The comparison branch or commit defining which files changed via `merge-base(base, HEAD)` through the current working tree. |
| Snapshot | An immutable server-assigned `snapshot_id` capturing one `(HEAD SHA, working-tree content)` state. |
| Section | An optional Markdown preamble or a `#`–`######` heading outside fenced code blocks up to the next heading, keyed by heading path and occurrence. |
| Base-change status | Per-section comparison against `merge-base(base, HEAD)` (`unchanged`, `added`, or `modified`), independent of per-section reading state (`Unreviewed`, `Reviewed`, `Updated`). |
| Draft / Published / Resolved comment | `draft`: private note never exported; `published`: agent-visible comment; `resolved`: addressed published comment collapsed in the UI and excluded from default export. |
| Orphaned comment | A saved comment whose anchored heading, source line range, or file changed or was removed in a later snapshot. |
| Deck gateway | The single-port `127.0.0.1:<port>` loopback HTTP listener started by `lens deck` serving pairing, the PWA shell, the card inbox, the progress view, and `/cards/<id>/...` mounts. |
| Waiting for You | The primary deck tab showing only actionable `waiting` cards needing human review or decision; empty when caught up. _Avoid:_ mixed feed. |
| Essence Progress | The secondary deck tab displaying status-only SEMAT Essence three-alpha progress snapshots (**Requirements**, **Software System**, **Work**) independently of **Waiting for You**. _Avoid:_ task board. |
| Actionable card (`review`) | An agent-pushed card targeting one `(worktree, branch, base)` context that waits in **Waiting for You** until `completed` or `dismissed` (**Defer** moves it to the back of **Waiting for You** while keeping it `waiting`). |
| Progress snapshot (`progress`) | A status-only typed JSON card keyed by `(project_id, initiative_id)` with canonical ID `progress:<project_id>:<initiative_id>` shown in **Essence Progress**; never enters **Waiting for You** and is never waitable. |
| Pairing code | A short-lived (`300s`), single-use high-entropy code generated by `lens deck pair` and exchanged once via `POST /pair`. |
| Paired device session | An independent, revocable browser session stored only as a salted cryptographic hash and presented via an `HttpOnly; Secure; SameSite=Strict` cookie. |
| Bare origin | A URL containing only `scheme://host[:port]` with no path beyond optional `/`, no query, no fragment, and no userinfo (for example, `https://host.ts.net`). |
| Waiter | An opt-in blocking `lens card push --wait` or `lens card wait` CLI call that waits for a `review` card revision to reach a terminal or waiter outcome. |
| Terminal outcome | The final resolved state of a `review` card: `completed` or `dismissed` (distinct from non-terminal **Defer** and from the `superseded` waiter outcome emitted on an in-place revision bump). |
| Pull-based inbox | An inbox model with zero push notifications or alerts: agents push cards in, and the human intentionally opens Lens to pull and review them. _Avoid:_ push notifications. |
| Owner-private external state | Persisted JSON files stored outside target Git repositories (keeping `git status` and `.git/` clean) with owner-only Unix permissions (`0700` directory, `0600` files). |
