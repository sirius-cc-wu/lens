---
type: "Execution Brief"
title: "Stage 4 Execution Brief: PB-9 Viewer Page & Admission Cleanup (Mode A -> Mode B)"
description: "Behavior-preserving refactoring brief: Commit 1 (Mode A parameter objects and extracted admission helpers) followed by Commit 2 (Mode B mechanical extraction of viewer::capability)."
id: "EXEC-PB9-VIEWER-CLEANUP"
status: "ready"
tags: [execution, pb-9, refactoring, viewer]
---

# Stage 4 Execution Brief: PB-9 Viewer Page & Admission Cleanup

## Governing References
- [AGENTS.md](../../AGENTS.md) (especially Module Boundaries lines 3–19 & Behavior-Oriented Tests lines 35–39)
- `/home/ccwu/foxpilot/agents/builder.md`
- [ADR-025](../decisions/adr-025-in-browser-source-code-rendering.md)

## Builder Stage 4 Isolation & Commit Rules (STRICT)
- Edit ONLY files under `src/`: `src/viewer/mod.rs`, `src/viewer/page.rs`, `src/viewer/capability.rs`, `src/viewer/routes.rs`, `src/viewer/state.rs`.
- NEVER edit, create, or stage files under `docs/`, `scratch/`, `README.md`, or `node_modules`.
- Stage ONLY explicit paths (`git add src/viewer/...`). NEVER run `git add .`, `git add -A`, or wildcards.
- **No function-body comments** in production code.
- **Zero Behavior Drift:** Emitted HTML bytes, HTTP statuses, headers, routes, error messages, and crate public APIs must remain 100% identical.

---

## Commit 1 (Mode A — Tactical Code-Smell Cleanup)
Commit message: `refactor(viewer): simplify source page parameter objects and admission helpers`

1. **Preserve Whole Object (`src/viewer/page.rs`, `src/viewer/routes.rs`):**
   - Change `source_page` signature to:
     `pub(super) fn source_page(file: &AuthorizedSourceFile, session_token: &str) -> String`
     (importing `crate::source_link::AuthorizedSourceFile`).
   - Update `routes.rs::source_view`: `SourceResolution::Authorized(file) => Some(source_page(&file, &state_clone.session_token))` (and update existing `page.rs` unit tests calling `source_page`).
2. **Introduce Parameter Objects (`src/viewer/page.rs`, `src/viewer/routes.rs`):**
   - Define:
     ```rust
     pub(super) struct SourceNotice<'a> {
         pub(super) relative_path: &'a str,
         pub(super) heading: &'a str,
         pub(super) message: &'a str,
         pub(super) revision: &'a str,
     }
     ```
     Update `pub(super) fn source_notice_page(notice: SourceNotice<'_>, session_token: &str) -> String`, its callers in `routes.rs::source_view`, and any unit tests.
   - Define private:
     ```rust
     struct SourceShell<'a> {
         main_classes: &'a str,
         relative_path: &'a str,
         revision: &'a str,
         header_meta: &'a str,
         body_html: &'a str,
     }
     ```
     Update `fn source_shell(shell: SourceShell<'_>, session_token: &str) -> String` and its callers in `source_page` and `source_notice_page`.
3. **Extract Cohesive Helpers (`src/viewer/state.rs`):**
   - Extract private:
     ```rust
     enum AdmissionSlot {
         Existing(usize),
         Ready {
             next_index: usize,
             known_ids: BTreeSet<String>,
         },
         CapReached,
     }
     ```
     with `ViewerState::reserve_admission_slot(&self, canonical_id: &str) -> AdmissionSlot` and `DocumentStore::push_admitted(&mut self, expected_index: usize, document: ViewerDocument) -> usize`.
   - Keep the exact lock discipline (`resolve_authorized_path` + `document_kind` before `admission_lock` → `reserve_admission_slot` under brief read lock → unlocked `read_bounded_utf8_from_file` + `render_document` → `push_admitted` under brief write lock) and exact runtime behavior.
4. Run `cargo test --locked` before proceeding to Commit 2.

---

## Commit 2 (Mode B — Mechanical Module Split)
Commit message: `refactor(viewer): extract HTML capability scanner into viewer::capability`

- Purely mechanical move (zero unrelated renaming, redesign, or behavior changes per `AGENTS.md` line 16):
  1. Create `src/viewer/capability.rs` containing `CapabilityAttribute`, `CAPABILITY_ATTRIBUTES`, `pub(super) fn inject_capability`, `is_capability_attribute`, `find_fragment_delimiter`, `push_capability_url`, `find_tag_end`, `scan`, and all capability scanner unit tests moved verbatim out of `src/viewer/page.rs`.
  2. Register `mod capability;` in `src/viewer/mod.rs`.
  3. Import `use super::capability::inject_capability;` in `src/viewer/page.rs` (keeping `inject_capability` reachable inside `viewer` if `page::tests` or other `viewer` submodules call it, or re-exporting only if needed — keep `src/viewer/routes.rs` untouched if it doesn't call `inject_capability`).

---

## Mandatory Verification Commands (After Commit 2)
1. `cargo fmt --check`
2. `RUSTFLAGS='-D warnings' cargo clippy --locked --lib --bins -- -D warnings`
3. `RUSTFLAGS='-D warnings' cargo clippy --locked --all-targets --all-features -- -D warnings`
4. `cargo +1.76.0 clippy --locked --all-targets --all-features -- -D warnings`
5. `cargo test --locked`
6. `npm run test:browser`
