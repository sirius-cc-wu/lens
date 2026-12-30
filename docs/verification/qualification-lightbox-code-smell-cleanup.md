---
type: "Qualification Verdict"
title: "Gate 2 & Gate 3 Qualification Verdict: Lightbox Code-Smell Cleanup"
description: "Stage 5 Gate 2 and Gate 3 verification receipt for refactor/lightbox-code-smell-cleanup (6e7200d), extracting ReparentedImage state, wheel symbolic constants, isPannable boolean state, drag/pinch helpers, no-op wheel early return, and split browser wheel tests."
id: "QUAL-LIGHTBOX-CODE-SMELL-CLEANUP"
status: "completed"
verified: { by: "process:gate2", at: "2026-12-31" }
tags: [verification, gate-2, gate-3, review-workbench, lightbox, refactoring]
generated: { by: "agent/thinker", at: "2026-12-31T04:31:00+08:00" }
---

# Gate 2 & Gate 3 Qualification Verdict: Lightbox Code-Smell Cleanup

- **Verdict:** **`VERIFIED`** (Gate 2 Round 1 unanimous `APPROVE` + `VERIFIED` on `6e7200d`; Gate 3 `prove-workbench` + `doctor` passed with `0` console/page/HTTP errors)
- **Branch / Commit:** `refactor/lightbox-code-smell-cleanup` over base `5aa04b4` on `main` (`6e7200d`)
- **Governing Specs:** [REQ-REVIEW-MOBILE-VIEWING](../requirements/review-workbench/mobile-viewing.md) (`R13`, `Ex 13.1–13.4`), [ARCH-REVIEW-WORKBENCH](../architecture/review-workbench.md) (`A1`, `A8`, `A11`), [ADR-005](../decisions/adr-005-controlled-renderer-browser-tests.md), [ADR-011](../decisions/adr-011-diagram-failure-controls.md), [ADR-029](../decisions/adr-029-review-workbench-boundaries.md)

## Gate 2 Review Summary

| Round | Commit | `code-review-and-quality` | `spec-qualification` | Summary |
|---|---|---|---|---|
| Round 1 | `6e7200d` | **`APPROVE`** (`0` blocking, `2` `Optional`, `1` `FYI`) | **`VERIFIED`** (`5/5` pillars passed, `0` blocking) | Verified strictly behavior-preserving extraction of `ReparentedImage` (`mountImage` / `restoreImage`), `WHEEL_LINE_PX = 16`, `WHEEL_ZOOM_NOTCH_PX = 100`, `isPannable`, `setDraggingState`, `startPinchGesture`, no-op wheel early return before `getStageAvailability()`, `dispatchWheel` helper, and 3 split wheel/backdrop Playwright tests preserving every prior assertion. |

## Gate 2 & Gate 3 Verification Evidence

### Web Bundle & Browser Suite (`6e7200d`)
1. `npm ci --prefer-offline --no-audit --no-fund && npm run web:typecheck && npm run web:build && npm run web:check` — exit `0` (TypeScript `strict: true`, zero `esbuild` warnings, zero checked-in bundle drift for `src/viewer/assets/review-lightbox.js`)
2. `npx playwright test tests/browser/review-lightbox.spec.mjs` — exit `0` (**`9 passed`**, `46.6s`):
   - `narrow_viewport_diagrams_and_wide_math_then_render_inline_with_contained_math_scroll`
   - `mermaid_lightbox_controls_pan_pinch_and_escape_then_zoom_pan_reset_and_restore_focus`
   - `plantuml_lightbox_reuses_loaded_image_without_refetch_and_refits_on_landscape_rotation`
   - `failed_plantuml_and_mermaid_renders_then_keep_error_disclosure_and_never_open_lightbox`
   - `zoomed_plantuml_image_mouse_drag_on_desktop_then_pans_without_native_drag_and_restores_draggable`
   - `zoomed_wide_diagram_with_single_axis_overflow_then_clamps_fitting_axis_to_zero`
   - `lightbox_fit_scale_wheel_and_ctrl_pinch_then_suppresses_scroll_and_zooms_proportionally`
   - `zoomed_lightbox_wheel_pixel_and_line_deltas_then_pans_in_expected_direction`
   - `zoomed_lightbox_backdrop_click_then_closes_without_drag`

### Rust Suite (`6e7200d`)
3. `cargo fmt --check` — exit `0`
4. `cargo test --locked` — exit `0` (**`441 passed, 0 failed, 0 ignored`**: `415` lib, `9` bin, `17` CLI integration, `0` doc)
5. `cargo clippy --locked --all-targets --all-features -- -D warnings` — exit `0`

### Gate 3 Runtime Harness (`6e7200d`, `target/debug/lens`)
6. `node scripts/verify-lens.mjs prove-workbench && node scripts/verify-lens.mjs doctor` — exit `0` (`review-workbench` and `doctor` proofs both `status: "passed"`, HTTP `200`, `consoleErrors: []`, `unexpectedHttpResponses: []`, `pageErrors: []`, `sandboxCleaned: true`, Chromium `159.0.8154.112`)

## Non-Blocking Notes

- **`Optional` (`web/src/review/review-lightbox.ts`, `web/src/review/lightbox/svg-prep.ts`):** Share named fallback dimension constants (`DEFAULT_INTRINSIC_WIDTH = 600`, `DEFAULT_INTRINSIC_HEIGHT = 400`) across `svg-prep.ts` and `review-lightbox.ts`.
- **`Optional` (`tests/browser/review-lightbox.spec.mjs`):** Extract a shared desktop Mermaid lightbox opener helper if additional wheel/pointer tests are added.
- **`FYI` (`web/src/review/review-lightbox.ts`):** Now `590` lines; if future responsibilities are added, `ReparentedImage` / `mountImage` / `restoreImage` already form a clean extraction seam under `web/src/review/lightbox/`.
