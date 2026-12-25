---
type: "System Sequence Diagram"
title: "SSD-01: Open a Markdown Target"
description: "Shows the developer, browser, Lens, and session-configured PlantUML server interactions for opening one Markdown target."
id: "SSD-01"
use_case: "UC-01"
scenario: "Open a readable Markdown file containing one or more PlantUML blocks."
status: "implemented"
tags: [analysis, ssd]
---

# SSD-01: Open a Markdown Target

Use case: `UC-01`, View a Markdown File with PlantUML Blocks

Scenario: The developer opens a readable Markdown file that contains one or
more PlantUML blocks.

Actors:

- Developer or technical writer
- Operating system browser
- Configured PlantUML server

```plantuml
@startuml
actor Developer
participant ":Lens" as Lens
actor Browser
participant "Configured PlantUML server" as PlantUML

Developer -> Lens: open_markdown_target(target_path)
Lens --> Developer: view_url
Developer -> Browser: open view_url
Browser -> Lens: request_document_view()
Lens --> Browser: rendered_markdown
Browser -> Lens: request_diagram(diagram_id)
Lens -> PlantUML: render_diagram(source)
PlantUML --> Lens: svg_or_rendering_failure
Lens --> Browser: diagram_or_failure
@enduml
```

System Events:

1. Developer -> Lens: `open_markdown_target(target_path)`
2. Lens -> Developer: `view_url` (printed to `stdout`).
3. Developer -> Browser: open `view_url`.
4. Browser -> Lens: `request_document_view()`
5. Browser -> Lens: `request_diagram(diagram_id)` for each recognized PlantUML
   block.

Discovered System Operations:

- `open_markdown_target(target_path)`: resolve one Markdown file, create a
  local viewing session with one fixed PlantUML server, and make its local URL
  available.
- `request_document_view()`: return the selected document with Markdown
  rendered and recognized PlantUML blocks represented as diagrams.
- `request_diagram(diagram_id)`: retrieve one selected diagram from the
  session-fixed PlantUML server without exposing an arbitrary file or URL
  request surface. See [OC-05](oc-05-request-diagram.md).

Extension: If target validation fails, `open_markdown_target(target_path)`
returns an actionable error and creates no viewing session. If diagram rendering
fails, `request_diagram(diagram_id)` returns a rendering failure; the browser
keeps the original PlantUML source visible and Lens does not contact a fallback
server. Passing the removed `--renderer` argument fails before
`open_markdown_target(target_path)` occurs.
