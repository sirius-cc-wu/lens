# Lens

Lens is a Unix (Linux, WSL, and macOS) command-line viewer for repository Markdown,
PlantUML, and Mermaid diagrams. It starts loopback-only browser sessions and
does not depend on Obsidian.

## Review Workbench

Run `lens review` inside any Git worktree to review changed Markdown specs,
diagrams, and source files side by side with per-section review tracking,
anchored draft/published comments, non-disruptive live updates, and
agent-ready Markdown/JSON export (`lens review export`).

https://github.com/user-attachments/assets/2d6b568e-24b9-4768-b318-c5451109a0fe

## Requirements

- A browser to open the loopback URL Lens prints.
- Rust 1.93 or newer to build from source.
- Network access to the selected PlantUML server. Lens uses
  `https://www.plantuml.com/plantuml` by default.

## Install

From a Lens checkout:

```bash
cargo install --path . --locked
```

## Release Archive

Build a release archive and its SHA-256 checksum for a supported Rust target:

```bash
scripts/package-release.sh --target x86_64-unknown-linux-gnu
```

The command writes `dist/lens-<version>-<target>.tar.gz` and a matching
`.sha256` file. The archive contains the `lens` binary, `README.md`, and
`LICENSE`. Verify the checksum before
extracting it.

## Use

```bash
lens
lens docs
lens docs/requirements/markdown-viewing/oc-02-open-document-root.md
lens diagrams/architecture.puml
lens --scope target docs/requirements/markdown-viewing
LENS_PLANTUML_SERVER=http://127.0.0.1:8080/plantuml lens docs
lens review
lens review --base main
lens review export
lens review export --json
lens stop
```

Lens is a focused human-review surface. A coding agent can locate a relevant
document with repository context and start Lens with that known path:

```bash
lens docs/requirements/markdown-viewing.md
```

A user working directly in a POSIX shell can compose Lens with a preferred file
finder:

```bash
lens "$(fd --type file --full-path '<file-pattern>' .)"
```

The shell replaces the `fd` expression with its output before Lens starts
(shell command substitution). The command must produce exactly one path because
Lens accepts one optional positional target. `fd` is only an example; Lens does
not install, invoke, or require it, and the file finder's root, matching, and
ignore behavior remain user-managed.

### Background views

An ordinary `lens` command starts or reuses one background Lens process for
the current operating-system user. It waits only until a new isolated viewing
session is ready, prints that loopback URL, and returns control to the terminal.
Open the URL in your preferred browser. Run another `lens <target>` from the
same terminal to create a separate view alongside the existing one.

Each command gets its own loopback listener, document set, target scope,
source-link boundary, and PlantUML server selection. Reusing the process does
not merge repositories across commands. Authorized visible, non-symlink `.md`,
`.markdown`, and `.puml` files created under the session's root after startup
can be admitted on demand when opened via `/documents/...`, while saving a
tracked document continues to refresh the session automatically.

If target validation fails, Lens reports the CLI error and prints no URL. If
the background process stops, every URL it owned stops with it; the next Lens
command automatically starts a replacement and recovers a stale local endpoint
without a cleanup command. Run `lens stop` to shut down the background service
and close its active loopback listeners cleanly.

By default, a current-directory, directory, Markdown, or `.puml` target inside
a Git repository uses the nearest enclosing repository as its document root. A
directory or current-directory target outside a recognized repository remains
its own root; a supported file uses its canonical parent. Lens recognizes
ordinary repositories, worktrees, and submodules from a non-symbolic-link
`.git` directory or regular `.git` file without running Git.

A directly named file remains the initial document. A selected directory
initially prefers its own root `README`, then its `docs/index`, then its first
discovered document. When that repository-scoped directory contains no
supported document, Lens falls back to the repository's normal initial
selection.

Lens discovers `.md`, `.markdown`, and `.puml` files under the document root.
It excludes hidden entries and symbolic links. Relative Markdown links resolve
to Markdown and PlantUML documents inside Lens (including newly created
visible, non-symlink `.md`, `.markdown`, and `.puml` files inside the session
root, admitted on demand up to 2 MB and 1,024 documents per session). A
relative link to another existing visible non-document regular file inside the
same root opens directly inside Lens's in-browser source viewer (`/source/...`).
All other local paths retain Lens's guidance behavior without exposing file
contents. Authored links and browser history support review of meaningful
document relationships. To review an unlinked document, start Lens with that
document as the target. A standalone `.puml` file renders as one diagram when
selected directly or requested through its document URL during the active
session.

A repository-scoped session reads supported visible documents throughout that
repository during discovery and refresh. The fixed discovered set authorizes
known document routes and relative Markdown links even though Lens does not
display it as a catalog. Use `--scope target` when the viewing session should
remain limited to the selected directory, current directory, or selected
file's parent.

### Review workbench

Run `lens review` inside any Git worktree (or pass `[PATH]` and optional
`--base <REF>`) to open a live loopback workbench for changed files:

```bash
lens review
lens review ~/Projects/my-repo.worktrees/feat-auth
lens review --base origin/develop
```

- **Base-branch resolution:** Uses `--base <REF>` when provided, otherwise
  `refs/remotes/origin/HEAD`, then `refs/remotes/origin/main` → `main` →
  `refs/remotes/origin/master` → `master`.
- **Docs-first sidebar & native views:** Groups **Specs & Docs** above **Code &
  Tests**; renders Markdown (frontmatter, KaTeX, Mermaid, PlantUML), standalone
  `.puml` files (`Diagram` / `Source` tabs), and line-numbered source files.
- **Per-section tracking & non-disruptive updates:** Mark individual Markdown
  sections or whole files `Reviewed`; subsequent edits display a sticky update
  banner so **Apply & Stay Here** preserves scroll position, active heading/`#L`
  anchor, open `<details>`, and unsaved draft comments. Switching branches
  freezes writes safely until **Switch Review Context** reloads.
- **Anchored comments (`Draft` → `Published`):** Attach `Blocker`, `Question`,
  or `Nit` notes to Markdown sections, single lines, Shift+click line ranges, or
  whole files. Drafts stay private until explicitly published via **Publish**
  or **Publish All Drafts**; invalidated anchors remain visible in **Orphaned
  Comments**.
- **Offline agent export:** Preview/copy from **Export Review for Agent** in the
  browser, or invoke `lens review export` offline (zero IPC, emits **Published**
  comments only):

```bash
lens review export
lens review export --json
lens review export ~/Projects/my-repo.worktrees/feat-auth --markdown
```

- **External state storage:** Persists owner-private (`0700`/`0600`) atomic JSON
  records strictly outside target repositories (`LENS_STATE_DIR` →
  `$XDG_STATE_HOME/lens/review` → `$HOME/.local/state/lens/review`).

### Hidden directories

Lens does not scan hidden directories when a repository is the document root.
To view documents beneath a hidden parent directory, open a visible nested
directory with target scope:

```bash
lens --scope target .hidden/docs
```

## In-Browser Source Links

A relative link to a qualifying non-document repository file inside the
session's canonical document root rewrites to `/source/{path}` and opens
directly inside the Lens browser viewer with line numbers, `#L{n}` /
`#L{start}-L{end}` highlighting, a `← Documentation` back-link, and automatic
refresh when edited on disk.

Lens serves source files only when the target is a readable, visible,
non-symbolic regular non-document file inside the session's canonical document
root. It never serves a missing file, directory, hidden path, symbolic link,
absolute path, target outside that root, or `.md`/`.markdown`/`.puml` document
on `/source/...` (documents route exclusively to `/documents/...`). Files
exceeding 2 MB or containing binary/non-UTF-8 content display clean browser
notices instead of failing or hanging, and Lens has zero external editor or
VS Code dependencies.

The root rule follows the selected session scope. For example, `lens docs`
inside a repository normally uses the repository root, so a link from
`docs/design.md` to `../src/lib.rs#L10` opens in Lens's in-browser source view.
With `lens --scope target docs`, the same source file is outside the session
root and retains its authored destination (returning Lens's 404 guidance page
if opened).

## PlantUML

Lens uses one PlantUML server for each viewing session. It defaults to
`https://www.plantuml.com/plantuml`. Set `LENS_PLANTUML_SERVER` before starting
Lens to use a self-hosted or private server instead; Lens trims surrounding
whitespace and trailing `/` characters from that base URL.

Every document page identifies server-based PlantUML rendering without exposing
the configured URL. A failed diagram request leaves the source visible; use its
**Retry diagram rendering** button after the same server is available again.
Lens does not fall back to the public server when a configured server fails.
Lens also does not provide local-command or disabled rendering modes, so
configure a controlled server before opening source that must not be sent to
the public service.

## Markdown Metadata

A short YAML header at the very beginning of a Markdown document (frontmatter)
is shown as document metadata before the rendered body. Simple fields appear as
labels and values; lists and nested fields retain their structure. Lens removes
the opening and closing `---` or `...` delimiters from the body. If the YAML is
invalid, the page explains how to correct the header and still renders the
Markdown body.

## Scope

Lens remains a documentation viewer. It does not render source-code files
or edit documents. Qualifying repository file links may hand their validated
local path to VS Code as described above.

## License

Lens is licensed under the [MIT License](LICENSE).

## Development

```bash
cargo fmt --check
cargo test --locked
cargo clippy --locked --all-targets --all-features -- -D warnings
```
