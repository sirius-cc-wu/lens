---
type: "System Sequence Diagram"
title: "SSD-02: Open and Navigate a Document Root"
description: "Shows the actor-system events for opening a document root and navigating to a discovered document."
id: "SSD-02"
use_case: [UC-02, UC-03, UC-04]
scenario: "Open a document root and follow a link to another discovered Markdown document."
status: "implemented"
tags: [analysis, ssd]
---

# SSD-02: Open and Navigate a Document Root

Use cases: `UC-02`, `UC-03`, and `UC-04`

Scenario: The developer opens a repository documentation directory and follows
a link to another discovered Markdown document outside that directory.

Actors:

- Developer or technical writer
- Operating system browser

```plantuml
@startuml
actor Developer
participant ":Lens" as Lens
actor Browser

Developer -> Lens: open_document_root(target_path?)
Lens --> Developer: view_url
Developer -> Browser: open view_url
Browser -> Lens: request_document(document_id)
Lens --> Browser: rendered_markdown
Browser -> Lens: request_document(linked_document_id)
Lens --> Browser: rendered_markdown
@enduml
```

System Events:

1. Developer -> Lens: `open_document_root(target_path?)`
2. Lens -> Developer: `view_url` (printed to `stdout`).
3. Developer -> Browser: open `view_url`.
4. Browser -> Lens: `request_document(document_id)`
5. Browser -> Lens: `request_document(linked_document_id)`

Discovered System Operations:

- `open_document_root(target_path?, scope?)`: resolve an authorized root,
  identify its Markdown and PlantUML documents, select an initial document,
  and make a viewing session available. Repository scope uses the nearest
  recognized repository for file, directory, and current-directory targets;
  target scope preserves the selected directory, current directory, or file
  parent as the root.
- `request_document(document_id)`: return one document known to the current
  viewing session.

Extension: If `document_id` is unknown to the viewing session, Lens returns a
guidance response and does not interpret the request as a filesystem path.

Root-selection extensions do not introduce another actor-system event. Nested
repositories select the nearest supported marker, a `.git` symbolic link is
ignored, and a target whose repository-relative path crosses a hidden entry
fails during `open_document_root`.
