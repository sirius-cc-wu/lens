import { expect, test as base } from "@playwright/test";

import { startReviewFixture } from "./review-fixture.mjs";

const RICH_DIAGRAM_SPEC = [
  "# Visual Architecture",
  "",
  "## Diagrams and Equations",
  "",
  "```plantuml",
  "@startuml",
  "Alice -> Bob: Request",
  "Bob --> Alice: Response",
  "@enduml",
  "```",
  "",
  "```mermaid",
  "flowchart LR",
  "  Start[Client] --> Gateway[API Gateway]",
  "  Gateway --> Worker[Background Worker]",
  "```",
  "",
  "$$\\sum_{k=1}^{n} \\left( a_{k,1} + a_{k,2} + a_{k,3} + a_{k,4} + a_{k,5} + a_{k,6} + a_{k,7} + a_{k,8} + a_{k,9} + a_{k,10} \\right) = \\prod_{j=1}^{m} \\left( b_{j,1} + b_{j,2} + b_{j,3} + b_{j,4} + b_{j,5} \\right)$$",
  "",
].join("\n");

const INVALID_DIAGRAM_SPEC = [
  "# Broken Diagrams",
  "",
  "```plantuml",
  "@startuml",
  "Alice -> Bob",
  "@enduml",
  "```",
  "",
  "```mermaid",
  "flowchart LR",
  "  A --> --> --> B",
  "  %%%invalid",
  "```",
  "",
].join("\n");

const STANDALONE_PUML = [
  "@startuml",
  "User -> Service: Open",
  "Service --> User: Ready",
  "@enduml",
  "",
].join("\n");

const test = base.extend({
  reviewFixture: async ({}, use) => {
    const fixture = await startReviewFixture({
      tempPrefix: "lens-review-lightbox-",
      baseFiles: {
        "README.md": "# Fixture\n\nBase readme.\n",
      },
      featureFiles: {
        "docs/requirements/visuals.md": RICH_DIAGRAM_SPEC,
        "docs/requirements/broken.md": INVALID_DIAGRAM_SPEC,
        "diagrams/flow.puml": STANDALONE_PUML,
      },
    });
    try {
      await use(fixture);
    } finally {
      await fixture.stop();
    }
  },
});

async function openFileFromSidebar(page, filePath) {
  const toggle = page.locator("[data-mobile-drawer-toggle]");
  if (await toggle.isVisible()) {
    await toggle.click();
  }
  await page.locator(`.review-file-link[data-file-path="${filePath}"]`).click();
  await expect(page.locator("#review-file-title")).toHaveText(filePath);
}

test("narrow_viewport_diagrams_and_wide_math_then_render_inline_with_contained_math_scroll", async ({
  page,
  reviewFixture,
}) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto(reviewFixture.session.url);
  await openFileFromSidebar(page, "docs/requirements/visuals.md");

  const plantUmlImg = page.locator('#review-document img[data-diagram][data-diagram-ready="1"]');
  const mermaidSvg = page.locator('#review-document .mermaid-target svg[data-diagram-ready="1"]');
  await expect(plantUmlImg).toBeVisible();
  await expect(mermaidSvg).toBeVisible();

  const mathContainer = page.locator("#review-document .katex-display").first();
  await expect(mathContainer).toBeVisible();
  const mathScrolls = await mathContainer.evaluate((el) => el.scrollWidth > el.clientWidth);
  expect(mathScrolls).toBe(true);

  const hasPageOverflow = await page.evaluate(
    () => document.documentElement.scrollWidth > window.innerWidth,
  );
  expect(hasPageOverflow).toBe(false);
});

test("mermaid_lightbox_controls_pan_pinch_and_escape_then_zoom_pan_reset_and_restore_focus", async ({
  page,
  reviewFixture,
}) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto(reviewFixture.session.url);
  await openFileFromSidebar(page, "docs/requirements/visuals.md");

  const mermaidSvg = page.locator('#review-document .mermaid-target svg[data-diagram-ready="1"]');
  await expect(mermaidSvg).toBeVisible();
  await expect(mermaidSvg).toHaveAttribute("role", "button");
  await expect(mermaidSvg).toHaveAttribute("tabindex", "0");

  await mermaidSvg.click();
  const dialog = page.locator('[role="dialog"][aria-modal="true"]');
  const canvas = page.locator("[data-lightbox-canvas]");
  const stage = page.locator("[data-lightbox-stage]");
  const zoomReadout = page.locator("[data-lightbox-zoom]");
  await expect(dialog).toBeVisible();

  const idsUnique = await page.evaluate(() => {
    const ids = Array.from(document.querySelectorAll("[id]")).map((el) => el.id);
    return ids.length === new Set(ids).size;
  });
  expect(idsUnique).toBe(true);
  const namespacedCount = await dialog.locator('svg[id^="review-lb-"]').count();
  expect(namespacedCount).toBe(1);

  await expect(zoomReadout).toHaveText("100%");
  await canvas.click();
  await expect(dialog).toBeVisible();
  await expect(zoomReadout).toHaveText("100%");

  await dialog.locator("[data-lightbox-zoom-in]").click();
  const zoomedScale = Number(await canvas.getAttribute("data-zoom-scale"));
  expect(zoomedScale).toBeGreaterThan(1);
  await expect(zoomReadout).toHaveText("125%");

  await canvas.click();
  await expect(dialog).toBeVisible();

  const stageBox = await stage.boundingBox();
  const centerX = stageBox.x + stageBox.width / 2;
  const centerY = stageBox.y + stageBox.height / 2;
  await page.mouse.move(centerX, centerY);
  await page.mouse.down();
  await page.mouse.move(centerX + 45, centerY + 30);
  await page.mouse.up();
  const pannedX = Number(await canvas.getAttribute("data-pan-x"));
  const pannedY = Number(await canvas.getAttribute("data-pan-y"));
  expect(pannedX !== 0 || pannedY !== 0).toBe(true);

  const scaleBeforePinch = Number(await canvas.getAttribute("data-zoom-scale"));
  await stage.evaluate((el) => {
    const rect = el.getBoundingClientRect();
    const cx = rect.left + rect.width / 2;
    const cy = rect.top + rect.height / 2;
    const dispatch = (type, pointerId, clientX, clientY) => {
      el.dispatchEvent(
        new PointerEvent(type, {
          bubbles: true,
          cancelable: true,
          pointerId,
          pointerType: "touch",
          clientX,
          clientY,
        }),
      );
    };
    dispatch("pointerdown", 1, cx - 30, cy);
    dispatch("pointerdown", 2, cx + 30, cy);
    dispatch("pointermove", 1, cx - 60, cy);
    dispatch("pointermove", 2, cx + 60, cy);
    dispatch("pointerup", 1, cx - 60, cy);
    dispatch("pointerup", 2, cx + 60, cy);
  });
  const scaleAfterPinch = Number(await canvas.getAttribute("data-zoom-scale"));
  expect(scaleAfterPinch).toBeGreaterThan(scaleBeforePinch);

  await dialog.locator("[data-lightbox-zoom-out]").click();
  const scaleAfterZoomOut = Number(await canvas.getAttribute("data-zoom-scale"));
  expect(scaleAfterZoomOut).toBeLessThan(scaleAfterPinch);

  await dialog.locator("[data-lightbox-reset]").click();
  await expect(zoomReadout).toHaveText("100%");
  await expect(canvas).toHaveAttribute("data-pan-x", "0");
  await expect(canvas).toHaveAttribute("data-pan-y", "0");

  await page.keyboard.press("Escape");
  await expect(dialog).toBeHidden();
  await expect(mermaidSvg).toBeFocused();

  await page.keyboard.press("Enter");
  await expect(dialog).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(dialog).toBeHidden();
  await expect(mermaidSvg).toBeFocused();

  await page.keyboard.press(" ");
  await expect(dialog).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(dialog).toBeHidden();
  await expect(mermaidSvg).toBeFocused();
});

test("plantuml_lightbox_reuses_loaded_image_without_refetch_and_refits_on_landscape_rotation", async ({
  page,
  reviewFixture,
}) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto(reviewFixture.session.url);
  await openFileFromSidebar(page, "docs/requirements/visuals.md");

  const markdownImg = page.locator('#review-document img[data-diagram][data-diagram-ready="1"]');
  await expect(markdownImg).toBeVisible();
  await expect(markdownImg).toHaveAttribute("role", "button");
  await expect(markdownImg).toHaveAttribute("tabindex", "0");
  await expect(markdownImg).toHaveClass(/review-diagram-zoomable/);

  const markdownDiagramRequests = [];
  const markdownListener = (request) => {
    if (request.url().includes("/review/diagrams/")) {
      markdownDiagramRequests.push(request.url());
    }
  };
  page.on("request", markdownListener);

  await markdownImg.click();
  const dialog = page.locator('[role="dialog"][aria-modal="true"]');
  const canvas = page.locator("[data-lightbox-canvas]");
  const stage = page.locator("[data-lightbox-stage]");
  await expect(dialog).toBeVisible();
  const modalImg = canvas.locator("img[data-diagram]");
  await expect(modalImg).toBeVisible();
  expect(await modalImg.getAttribute("role")).toBeNull();
  expect(await modalImg.getAttribute("tabindex")).toBeNull();
  expect(await modalImg.getAttribute("aria-label")).toBeNull();
  await expect(modalImg).not.toHaveClass(/review-diagram-zoomable/);

  await canvas.click();
  await expect(dialog).toBeVisible();

  await page.setViewportSize({ width: 844, height: 390 });
  await expect
    .poll(async () => {
      const boxes = await page.evaluate(() => {
        const vw = window.innerWidth;
        const vh = window.innerHeight;
        const canvasRect = document.querySelector("[data-lightbox-canvas]").getBoundingClientRect();
        const controls = [
          "[data-lightbox-zoom-out]",
          "[data-lightbox-zoom-in]",
          "[data-lightbox-reset]",
          "[data-lightbox-close]",
        ].map((sel) => document.querySelector(sel).getBoundingClientRect());
        const controlsVisible = controls.every(
          (r) => r.width > 0 && r.height > 0 && r.left >= 0 && r.top >= 0 && r.right <= vw && r.bottom <= vh,
        );
        const canvasFits =
          canvasRect.width > 0 &&
          canvasRect.height > 0 &&
          canvasRect.left >= 0 &&
          canvasRect.right <= vw &&
          canvasRect.bottom <= vh;
        return controlsVisible && canvasFits;
      });
      return boxes;
    })
    .toBe(true);

  await stage.click({ position: { x: 10, y: 10 } });
  await expect(dialog).toBeHidden();
  await expect(markdownImg).toBeVisible();
  await expect(markdownImg).toHaveAttribute("role", "button");
  await expect(markdownImg).toHaveAttribute("tabindex", "0");
  await expect(markdownImg).toHaveClass(/review-diagram-zoomable/);
  await expect(markdownImg).toBeFocused();
  expect(markdownDiagramRequests).toEqual([]);
  page.off("request", markdownListener);

  await page.setViewportSize({ width: 390, height: 844 });
  await openFileFromSidebar(page, "diagrams/flow.puml");
  const pumlImg = page.locator('#review-document img[data-diagram][data-diagram-ready="1"]');
  await expect(pumlImg).toBeVisible();

  const pumlDiagramRequests = [];
  const pumlListener = (request) => {
    if (request.url().includes("/review/diagrams/")) {
      pumlDiagramRequests.push(request.url());
    }
  };
  page.on("request", pumlListener);

  await pumlImg.click();
  await expect(dialog).toBeVisible();
  await dialog.locator("[data-lightbox-close]").click();
  await expect(dialog).toBeHidden();
  await expect(pumlImg).toBeVisible();
  expect(pumlDiagramRequests).toEqual([]);
  page.off("request", pumlListener);
});

test("failed_plantuml_and_mermaid_renders_then_keep_error_disclosure_and_never_open_lightbox", async ({
  page,
  reviewFixture,
}) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.route("**/review/diagrams/**", (route) =>
    route.fulfill({
      status: 502,
      contentType: "text/plain",
      body: "renderer unavailable",
    }),
  );
  await page.goto(reviewFixture.session.url);
  await openFileFromSidebar(page, "docs/requirements/broken.md");

  const errors = page.locator("#review-document .diagram-error");
  await expect(errors).toHaveCount(2);
  await expect(errors.nth(0)).toBeVisible();
  await expect(errors.nth(1)).toBeVisible();

  const sources = page.locator("#review-document .diagram-source");
  await expect(sources).toHaveCount(2);
  await expect(sources.nth(0)).toHaveAttribute("open", "");
  await expect(sources.nth(1)).toHaveAttribute("open", "");

  await expect(page.locator("#review-document [data-diagram-ready]")).toHaveCount(0);
  await expect(page.locator("#review-document .review-diagram-zoomable")).toHaveCount(0);
  await expect(page.locator('#review-document [role="button"]')).toHaveCount(0);

  await errors.nth(0).click();
  await errors.nth(1).click();
  const figures = page.locator("#review-document .diagram");
  await expect(figures).toHaveCount(2);
  await figures.nth(0).click({ position: { x: 8, y: 8 } });
  await figures.nth(1).click({ position: { x: 8, y: 8 } });
  const failedImg = page.locator("#review-document img[data-diagram]");
  await expect(failedImg).toHaveCount(1);
  await failedImg.click({ force: true });
  await sources.nth(0).locator("summary").click();
  await sources.nth(1).locator("summary").click();
  await expect(sources.nth(0)).not.toHaveAttribute("open", "");
  await expect(sources.nth(1)).not.toHaveAttribute("open", "");
  await expect(page.locator('[role="dialog"]:visible')).toHaveCount(0);
});
