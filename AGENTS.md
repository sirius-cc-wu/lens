# Repository Agent Guidance

## Module Boundaries

- Prefer cohesive modules over size targets. A source file should have one primary reason to change.
- Before adding another responsibility to a file over roughly 500 non-test lines, evaluate whether it should be split.
- Split when at least two of these signals are present:
  - The file contains concerns that can change independently.
  - A concern has its own types, helpers, dependencies, and tests.
  - Imports are used by only one substantial section of the file.
  - A crate root or module entry point mixes public API declarations with substantial implementation.
  - Understanding or testing one concern requires navigating unrelated sections.
- Split along domain or capability boundaries, not into similarly sized chunks.
- Keep tightly coupled types and helpers together. Place tests with the module that owns the behavior.
- Make structural extraction mechanical: preserve behavior and public paths, using re-exports where necessary.
- Do not combine a file split with unrelated renaming, redesign, or abstraction changes.
- Do not create tiny pass-through modules or one-file-per-type structures solely to reduce line count.
- Once multiple implementation modules exist, keep `lib.rs` and `mod.rs` focused on module declarations and intentional public re-exports.
- After a Rust module split, run `cargo fmt --check`, `cargo test --locked`, and `cargo clippy --locked --all-targets --all-features -- -D warnings`.

## Technical Documentation

- Introduce project-specific concepts and specialized technical or process jargon in plain language on first use, followed by the canonical term in parentheses.
- Name test scenarios for the behavior being verified, not jargon such as "happy path," "gating," or "soak."
- Prefer the concrete resource or operation over generic phrases such as "resource acquisition," while retaining exact identifiers needed to match code and logs.
- Before completing work that adds or materially changes a PlantUML block, validate it with the configured PlantUML server. If the server is unavailable, report the skipped validation rather than claiming the diagram is verified.

## Documentation Layout

Repository documentation follows Thinker's 4-layer layout with OKF v0.2 YAML frontmatter (`type`, `title`, `description`, `status`):

- `VISION.md` — product vision, scope, principles, and non-goals
- `docs/proposals/` — Layer 1 point-in-time intent and design proposals (frozen once decided)
- `docs/requirements/` — Layer 2a living prescriptive rules, use cases, SSDs, and operation contracts (`<id>.md` + `<id>/`)
- `docs/architecture/` — Layer 2b living subsystem architecture and technical designs (`<id>.md` + `<id>/`)
- `docs/decisions/` — Layer 3 concise, immutable pure-text ADRs (`accepted | superseded | deprecated`, YAML `status`/`date` only)
- `docs/execution/` — Layer 4 ephemeral per-slice builder plans (deleted after Gate 2 qualification)
- `docs/verification/` — Gate 2 qualification and conformance records (`qualification-<module-id>.md`, `conformance-<module-id>.md`)
- `docs/glossary.md` — shared domain vocabulary

Do not commit generated `docs/*/index.md` files.

## Verification Records

- Record completed Gate 2 qualification and baseline conformance results under `docs/verification/` (`qualification-<module-id>.md`, `conformance-<module-id>.md`).
- Legacy PR and slice review records remain accessible in git history under the former `docs/reviews/` and `docs/iterations/` paths.

## Behavior-Oriented Tests

- Name tests `<condition_or_action>_then_<observable_result>`, such as `missing_shutdown_ack_then_times_out_and_marks_rescan_failed`.
- Structure tests around setup, one primary action, and observable verification, expressing intent through test names, focused helpers, and assertions rather than function-body comments (`// Arrange`, `// Act`, `// Assert`). Reserve comments inside function or method bodies strictly for mandatory safety or tool directives (e.g., `// SAFETY:`).
- Verify one coherent behavior per test.
