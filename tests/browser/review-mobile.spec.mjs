import { writeFile } from "node:fs/promises";
import { join } from "node:path";

import { expect, test as base } from "@playwright/test";

import { runGit, startReviewFixture } from "./review-fixture.mjs";

function buildLongSpec() {
  const paragraphs = [];
  for (let i = 1; i <= 40; i += 1) {
    paragraphs.push(
      `Paragraph ${i}: Persistent sticky headers, responsive drawers, and bottom section footers keep navigation predictable on long specifications.`,
    );
  }
  return [
    "# Overview",
    "",
    paragraphs.slice(0, 20).join("\n\n"),
    "",
    "# Deep Details {#deep-details}",
    "",
    paragraphs.slice(20).join("\n\n"),
    "",
  ].join("\n");
}

function buildLongSource() {
  const lines = [];
  for (let i = 1; i <= 60; i += 1) {
    lines.push(`pub fn item_${i}() -> usize { ${i} }`);
  }
  return `${lines.join("\n")}\n`;
}

function buildReviewViewUrl(sessionUrl, relativePath, hash) {
  const url = new URL(sessionUrl);
  url.pathname = `/review/view/${relativePath}`;
  url.hash = hash || "";
  return url.toString();
}

const test = base.extend({
  reviewFixture: async ({}, use) => {
    const fixture = await startReviewFixture({
      tempPrefix: "lens-review-mobile-",
      baseFiles: {
        "README.md": "# Fixture\n\nBase readme.\n",
      },
      featureFiles: {
        "docs/requirements/mobile.md": buildLongSpec(),
        "README.md": "# Fixture\n\nUpdated mobile fixture readme.\n",
        "src/lib.rs": buildLongSource(),
      },
    });
    try {
      await use(fixture);
    } finally {
      await fixture.stop();
    }
  },
});

test("narrow_viewport_full_width_and_files_drawer_selection_then_has_no_overflow_and_closes_drawer", async ({
  page,
  reviewFixture,
}) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto(reviewFixture.session.url);

  const toggle = page.locator("[data-mobile-drawer-toggle]");
  const sidebar = page.locator("#review-sidebar");
  const backdrop = page.locator("#review-drawer-backdrop");

  await expect(toggle).toBeVisible();
  await expect(toggle).toHaveAttribute("aria-expanded", "false");
  await expect(toggle).toHaveAttribute("aria-controls", "review-sidebar");
  await expect(backdrop).toBeHidden();

  const initialOverflow = await page.evaluate(
    () => document.documentElement.scrollWidth <= window.innerWidth,
  );
  expect(initialOverflow).toBe(true);

  await toggle.click();
  await expect(toggle).toHaveAttribute("aria-expanded", "true");
  await expect(sidebar).toHaveClass(/is-open/);
  await expect(backdrop).toBeVisible();

  await sidebar.locator('.review-file-link[data-file-path="docs/requirements/mobile.md"]').click();
  await expect(page.locator("#review-file-title")).toHaveText("docs/requirements/mobile.md");
  await expect(toggle).toHaveAttribute("aria-expanded", "false");
  await expect(sidebar).not.toHaveClass(/is-open/);
  await expect(backdrop).toBeHidden();

  const docOverflow = await page.evaluate(
    () => document.documentElement.scrollWidth <= window.innerWidth,
  );
  expect(docOverflow).toBe(true);
});

test("narrow_viewport_drawer_dismissal_via_escape_close_and_backdrop_then_keeps_file_and_restores_focus", async ({
  page,
  reviewFixture,
}) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto(reviewFixture.session.url);

  const toggle = page.locator("[data-mobile-drawer-toggle]");
  const sidebar = page.locator("#review-sidebar");
  const closeBtn = page.locator("[data-mobile-drawer-close]");
  const backdrop = page.locator("#review-drawer-backdrop");

  await toggle.click();
  await sidebar.locator('.review-file-link[data-file-path="docs/requirements/mobile.md"]').click();
  await expect(page.locator("#review-file-title")).toHaveText("docs/requirements/mobile.md");

  await toggle.click();
  await expect(sidebar).toHaveClass(/is-open/);
  await expect(closeBtn).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(sidebar).not.toHaveClass(/is-open/);
  await expect(toggle).toHaveAttribute("aria-expanded", "false");
  await expect(toggle).toBeFocused();
  await expect(page.locator("#review-file-title")).toHaveText("docs/requirements/mobile.md");

  await toggle.click();
  await expect(sidebar).toHaveClass(/is-open/);
  await closeBtn.click();
  await expect(sidebar).not.toHaveClass(/is-open/);
  await expect(toggle).toHaveAttribute("aria-expanded", "false");
  await expect(toggle).toBeFocused();
  await expect(page.locator("#review-file-title")).toHaveText("docs/requirements/mobile.md");

  await toggle.click();
  await expect(backdrop).toBeVisible();
  await backdrop.click({ position: { x: 360, y: 400 } });
  await expect(sidebar).not.toHaveClass(/is-open/);
  await expect(backdrop).toBeHidden();
  await expect(toggle).toHaveAttribute("aria-expanded", "false");
  await expect(toggle).toBeFocused();
  await expect(page.locator("#review-file-title")).toHaveText("docs/requirements/mobile.md");

  await toggle.click();
  await expect(sidebar).toHaveClass(/is-open/);
  await expect(toggle).toHaveAttribute("aria-expanded", "true");
  await sidebar.locator("[data-open-export]").click();
  const exportDialog = page.locator('[role="dialog"][aria-modal="true"]');
  await expect(exportDialog).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(exportDialog).toBeHidden();
  await expect(sidebar).toHaveClass(/is-open/);
  await expect(toggle).toHaveAttribute("aria-expanded", "true");
  await page.keyboard.press("Escape");
  await expect(sidebar).not.toHaveClass(/is-open/);
  await expect(toggle).toHaveAttribute("aria-expanded", "false");
  await expect(toggle).toBeFocused();

  const stickyTop = page.locator("#review-sticky-top");
  await page.evaluate(() => window.scrollTo(0, 200));
  await expect(stickyTop).toHaveClass(/is-header-hidden/);
  const focusStrandedInHeader = await page.evaluate(() => {
    const sticky = document.getElementById("review-sticky-top");
    return Boolean(sticky && document.activeElement && sticky.contains(document.activeElement));
  });
  expect(focusStrandedInHeader).toBe(false);
});

test("narrow_viewport_scroll_down_and_safe_restore_triggers_then_transform_hides_and_restores_without_jump", async ({
  page,
  reviewFixture,
}) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto(reviewFixture.session.url);

  const toggle = page.locator("[data-mobile-drawer-toggle]");
  const stickyTop = page.locator("#review-sticky-top");
  await toggle.click();
  await page.locator('.review-file-link[data-file-path="docs/requirements/mobile.md"]').click();
  await expect(page.locator("#review-file-title")).toHaveText("docs/requirements/mobile.md");

  const initialStickyMetrics = await page.evaluate(() => {
    const height = document.getElementById("review-sticky-top").getBoundingClientRect().height;
    const offset = Number.parseFloat(
      window.getComputedStyle(document.documentElement).getPropertyValue("--review-sticky-offset"),
    );
    return { height, offset };
  });
  expect(initialStickyMetrics.offset).toBeCloseTo(Math.ceil(initialStickyMetrics.height + 12), 1);

  await page.evaluate(() => window.scrollTo(0, 200));
  await expect(stickyTop).toHaveClass(/is-header-hidden/);
  const heightHidden = await stickyTop.evaluate((el) => el.getBoundingClientRect().height);
  expect(heightHidden).toBeCloseTo(initialStickyMetrics.height, 1);

  const visibleParagraph = page
    .locator('section.review-section[data-section-key*="Overview"] p')
    .nth(2);
  await page.evaluate(() => window.scrollTo(0, 120));
  await expect(stickyTop).not.toHaveClass(/is-header-hidden/);
  const scrollAfterUp = await page.evaluate(() => window.scrollY);
  expect(scrollAfterUp).toBe(120);
  const paragraphTopBeforeHide = await visibleParagraph.evaluate(
    (el) => el.getBoundingClientRect().top,
  );
  await page.evaluate(() => window.scrollTo(0, 200));
  await expect(stickyTop).toHaveClass(/is-header-hidden/);
  await page.evaluate(() => window.scrollTo(0, 120));
  await expect(stickyTop).not.toHaveClass(/is-header-hidden/);
  const paragraphTopAfterRestore = await visibleParagraph.evaluate(
    (el) => el.getBoundingClientRect().top,
  );
  expect(Math.abs(paragraphTopAfterRestore - paragraphTopBeforeHide)).toBeLessThanOrEqual(2);

  await page.evaluate(() => window.scrollTo(0, 200));
  await expect(stickyTop).toHaveClass(/is-header-hidden/);
  await expect
    .poll(async () =>
      stickyTop.evaluate((el) => {
        const height = el.getBoundingClientRect().height;
        const m42 = new DOMMatrixReadOnly(window.getComputedStyle(el).transform).m42;
        return m42 <= -height + 1;
      }),
    )
    .toBe(true);
  const paragraphTopWhileHidden = await visibleParagraph.evaluate(
    (el) => el.getBoundingClientRect().top,
  );
  await toggle.focus();
  await expect(stickyTop).not.toHaveClass(/is-header-hidden/);
  await expect(toggle).toBeFocused();
  const paragraphTopAfterFocusReveal = await visibleParagraph.evaluate(
    (el) => el.getBoundingClientRect().top,
  );
  expect(Math.abs(paragraphTopAfterFocusReveal - paragraphTopWhileHidden)).toBeLessThanOrEqual(2);

  const overview = page.locator('section.review-section[data-section-key*="Overview"]');
  await overview.locator('[data-add-section-comment="bottom"]').click();
  const editor = overview.locator("textarea[data-draft-key]");
  await expect(editor).toBeFocused();
  const targetScrollY = await page.evaluate(() => {
    const active = document.activeElement;
    if (active && typeof active.blur === "function") active.blur();
    const form = document.querySelector("form[data-comment-form]");
    const formRect = form.getBoundingClientRect();
    return Math.max(200, window.scrollY + formRect.top - 220);
  });
  await expect(async () => {
    await page.evaluate((y) => window.scrollTo(0, y), targetScrollY);
    await page.evaluate((y) => window.scrollTo(0, y + 60), targetScrollY);
    await expect(stickyTop).toHaveClass(/is-header-hidden/, { timeout: 200 });
  }).toPass({ timeout: 2000 });
  const editorVisibility = await page.evaluate(() => {
    const textarea = document.querySelector("textarea[data-draft-key]");
    const rect = textarea.getBoundingClientRect();
    const stickyBottom = document.getElementById("review-sticky-top").getBoundingClientRect().height;
    return {
      top: rect.top,
      bottom: rect.bottom,
      stickyBottom,
      innerHeight: window.innerHeight,
      scrollY: window.scrollY,
    };
  });
  expect(editorVisibility.top).toBeGreaterThanOrEqual(editorVisibility.stickyBottom);
  expect(editorVisibility.bottom).toBeLessThanOrEqual(editorVisibility.innerHeight);
  await editor.focus();
  await expect(stickyTop).not.toHaveClass(/is-header-hidden/);
  await expect(editor).toBeFocused();
  const scrollAfterFocus = await page.evaluate(() => window.scrollY);
  expect(scrollAfterFocus).toBe(editorVisibility.scrollY);

  await page.evaluate(() => {
    const active = document.activeElement;
    if (active && typeof active.blur === "function") active.blur();
    window.scrollTo(0, Math.max(window.scrollY, 200) + 180);
  });
  await expect(stickyTop).toHaveClass(/is-header-hidden/);
  const anchorParagraph = page
    .locator('section.review-section[data-section-key*="Deep Details"] p')
    .first();
  const anchorBeforeBanner = await anchorParagraph.evaluate((el) => el.getBoundingClientRect().top);

  await writeFile(
    join(reviewFixture.repoDir, "docs/requirements/mobile.md"),
    `${buildLongSpec()}\nExtra trailing note.\n`,
  );
  const updateBanner = page.locator('.review-banner[data-banner-kind="update"]');
  await expect(updateBanner).toBeVisible();
  await expect(stickyTop).not.toHaveClass(/is-header-hidden/);
  const stackMetrics = await page.evaluate(() => {
    const sticky = document.getElementById("review-sticky-top");
    const banner = document.querySelector('.review-banner[data-banner-kind="update"]');
    const header = document.getElementById("review-file-header");
    const offset = Number.parseFloat(
      window.getComputedStyle(document.documentElement).getPropertyValue("--review-sticky-offset"),
    );
    return {
      stickyHeight: sticky.getBoundingClientRect().height,
      offset,
      bannerBottom: banner.getBoundingClientRect().bottom,
      headerTop: header.getBoundingClientRect().top,
    };
  });
  expect(stackMetrics.bannerBottom).toBeLessThanOrEqual(stackMetrics.headerTop + 1);
  expect(stackMetrics.stickyHeight).toBeGreaterThan(initialStickyMetrics.height);
  expect(stackMetrics.offset).toBeCloseTo(Math.ceil(stackMetrics.stickyHeight + 12), 1);
  const anchorAfterBanner = await anchorParagraph.evaluate((el) => el.getBoundingClientRect().top);
  expect(Math.abs(anchorAfterBanner - anchorBeforeBanner)).toBeLessThanOrEqual(2);
});

test("narrow_viewport_fragment_navigation_then_lands_below_sticky_header_without_hiding", async ({
  page,
  reviewFixture,
}) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto(
    buildReviewViewUrl(reviewFixture.session.url, "docs/requirements/mobile.md", "#deep-details"),
  );
  const stickyTop = page.locator("#review-sticky-top");
  const deepHeading = page.locator("#deep-details");
  await expect(page.locator("#review-file-title")).toHaveText("docs/requirements/mobile.md");
  await expect(deepHeading).toBeVisible();
  await expect(stickyTop).not.toHaveClass(/is-header-hidden/);
  const headingMetrics = await page.evaluate(() => {
    const sticky = document.getElementById("review-sticky-top").getBoundingClientRect();
    const heading = document.getElementById("deep-details").getBoundingClientRect();
    return { scrollY: window.scrollY, stickyBottom: sticky.bottom, headingTop: heading.top };
  });
  expect(headingMetrics.scrollY).toBeGreaterThan(48);
  expect(headingMetrics.headingTop).toBeGreaterThanOrEqual(headingMetrics.stickyBottom - 1);

  await page.goto(buildReviewViewUrl(reviewFixture.session.url, "src/lib.rs", "#L35"));
  const targetRow = page.locator("tr#L35");
  await expect(page.locator("#review-file-title")).toHaveText("src/lib.rs");
  await expect(targetRow).toHaveClass(/source-line-targeted/);
  await expect(stickyTop).not.toHaveClass(/is-header-hidden/);
  const lineMetrics = await page.evaluate(() => {
    const sticky = document.getElementById("review-sticky-top").getBoundingClientRect();
    const row = document.getElementById("L35").getBoundingClientRect();
    return {
      scrollY: window.scrollY,
      stickyBottom: sticky.bottom,
      rowTop: row.top,
      rowBottom: row.bottom,
      innerHeight: window.innerHeight,
    };
  });
  expect(lineMetrics.scrollY).toBeGreaterThan(48);
  expect(lineMetrics.rowTop).toBeGreaterThanOrEqual(lineMetrics.stickyBottom - 1);
  expect(lineMetrics.rowBottom).toBeLessThanOrEqual(lineMetrics.innerHeight);
});

test("viewport_resize_across_breakpoint_then_closes_drawer_and_clears_hidden_header_state", async ({
  page,
  reviewFixture,
}) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto(reviewFixture.session.url);

  const toggle = page.locator("[data-mobile-drawer-toggle]");
  const sidebar = page.locator("#review-sidebar");
  const backdrop = page.locator("#review-drawer-backdrop");
  const stickyTop = page.locator("#review-sticky-top");

  await toggle.click();
  await page.locator('.review-file-link[data-file-path="docs/requirements/mobile.md"]').click();
  await expect(page.locator("#review-file-title")).toHaveText("docs/requirements/mobile.md");

  await page.evaluate(() => window.scrollTo(0, 220));
  await expect(stickyTop).toHaveClass(/is-header-hidden/);

  await page.setViewportSize({ width: 1440, height: 900 });
  await expect(stickyTop).not.toHaveClass(/is-header-hidden/);
  await expect(toggle).toBeHidden();
  await expect(sidebar).toBeVisible();
  await expect(backdrop).toBeHidden();

  await page.setViewportSize({ width: 390, height: 844 });
  await toggle.click();
  await expect(sidebar).toHaveClass(/is-open/);
  await expect(backdrop).toBeVisible();

  await page.setViewportSize({ width: 1440, height: 900 });
  await expect(sidebar).not.toHaveClass(/is-open/);
  await expect(backdrop).toBeHidden();
  await expect(toggle).toBeHidden();
});

test("desktop_viewport_long_document_scroll_then_keeps_sidebar_and_sticky_header_pinned", async ({
  page,
  reviewFixture,
}) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto(reviewFixture.session.url);

  const toggle = page.locator("[data-mobile-drawer-toggle]");
  const sidebar = page.locator("#review-sidebar");
  const stickyTop = page.locator("#review-sticky-top");

  await expect(sidebar).toBeVisible();
  await expect(toggle).toBeHidden();

  await sidebar.locator('.review-file-link[data-file-path="docs/requirements/mobile.md"]').click();
  await expect(page.locator("#review-file-title")).toHaveText("docs/requirements/mobile.md");

  await page.evaluate(() => window.scrollTo(0, 500));
  await expect(stickyTop).not.toHaveClass(/is-header-hidden/);
  const rect = await stickyTop.evaluate((el) => el.getBoundingClientRect());
  expect(rect.top).toBeGreaterThanOrEqual(0);
  expect(rect.top).toBeLessThanOrEqual(2);
  expect(rect.bottom).toBeGreaterThan(0);
  await expect(page.locator("#review-file-header")).toBeVisible();
});

for (const viewport of [
  { width: 1440, height: 900 },
  { width: 390, height: 844 },
]) {
  test(`section_top_bar_and_bottom_footer_at_${viewport.width}x${viewport.height}_then_share_editor_sync_status_and_disable_when_frozen`, async ({
    page,
    reviewFixture,
  }) => {
    await page.setViewportSize(viewport);
    await page.goto(reviewFixture.session.url);

    if (viewport.width <= 768) {
      await page.locator("[data-mobile-drawer-toggle]").click();
    }
    await page.locator('.review-file-link[data-file-path="docs/requirements/mobile.md"]').click();
    await expect(page.locator("#review-file-title")).toHaveText("docs/requirements/mobile.md");

    const overview = page.locator('section.review-section[data-section-key*="Overview"]');
    const topBar = overview.locator(".review-section-bar");
    const footer = overview.locator(".review-section-footer");
    const topAdd = overview.locator('[data-add-section-comment="top"]');
    const bottomAdd = overview.locator('[data-add-section-comment="bottom"]');
    const footerMark = footer.locator("[data-mark-section]");
    const topPill = topBar.locator("[data-section-status-pill]");

    await expect(topBar.locator("[data-mark-section]")).toHaveCount(0);
    await expect(topAdd).toBeVisible();
    await expect(bottomAdd).toBeVisible();
    await expect(footerMark).toHaveText("Mark Reviewed");
    await expect(footerMark).toHaveAttribute("aria-pressed", "false");
    const unreviewedBg = await footerMark.evaluate((el) => getComputedStyle(el).backgroundColor);
    expect(unreviewedBg).not.toBe("rgb(35, 99, 60)");
    await expect(topPill).toHaveText("Unreviewed");

    const topAddBox = await topAdd.boundingBox();
    const bottomAddBox = await bottomAdd.boundingBox();
    const footerMarkBox = await footerMark.boundingBox();
    expect(topAddBox).not.toBeNull();
    expect(bottomAddBox).not.toBeNull();
    expect(footerMarkBox).not.toBeNull();
    expect(footerMarkBox.x + footerMarkBox.width).toBeLessThanOrEqual(bottomAddBox.x);
    expect(
      Math.abs(bottomAddBox.x + bottomAddBox.width - (topAddBox.x + topAddBox.width)),
    ).toBeLessThanOrEqual(2);

    await topAdd.click();
    await expect(overview.locator("form[data-comment-form]")).toHaveCount(1);
    const seedEditor = overview.locator("textarea[data-draft-key]");
    await expect(seedEditor).toBeFocused();
    await seedEditor.fill("Existing saved comment.");
    await overview.locator('button[type="submit"]').click();
    await expect(overview.locator(".review-comment-card")).toHaveCount(1);
    await expect(overview.locator(".review-comment-body")).toHaveText("Existing saved comment.");

    await page.evaluate(() => window.scrollTo(0, 0));
    const footerBelowFold = await footer.evaluate(
      (el) => el.getBoundingClientRect().top > window.innerHeight,
    );
    expect(footerBelowFold).toBe(true);

    await topAdd.click();
    await expect(overview.locator("form[data-comment-form]")).toHaveCount(1);
    const editor = overview.locator("textarea[data-draft-key]");
    await expect(editor).toBeFocused();
    await editor.fill("Shared draft note from top action.");

    const layoutCheck = await overview.evaluate((sectionEl) => {
      const footerEl = sectionEl.querySelector(".review-section-footer");
      const cardEl = sectionEl.querySelector(".review-comment-card");
      const formEl = sectionEl.querySelector("form[data-comment-form]");
      const stickyRect = document.getElementById("review-sticky-top").getBoundingClientRect();
      const formRect = formEl.getBoundingClientRect();
      const footerBeforeCard =
        (footerEl.compareDocumentPosition(cardEl) & Node.DOCUMENT_POSITION_FOLLOWING) !== 0;
      const cardBeforeForm =
        (cardEl.compareDocumentPosition(formEl) & Node.DOCUMENT_POSITION_FOLLOWING) !== 0;
      return {
        footerBeforeCard,
        cardBeforeForm,
        formTop: formRect.top,
        formBottom: formRect.bottom,
        stickyBottom: stickyRect.bottom,
        innerHeight: window.innerHeight,
      };
    });
    expect(layoutCheck.footerBeforeCard).toBe(true);
    expect(layoutCheck.cardBeforeForm).toBe(true);
    expect(layoutCheck.formTop).toBeGreaterThanOrEqual(layoutCheck.stickyBottom);
    expect(layoutCheck.formBottom).toBeLessThanOrEqual(layoutCheck.innerHeight);

    await bottomAdd.click();
    await expect(overview.locator("form[data-comment-form]")).toHaveCount(1);
    await expect(editor).toBeFocused();
    await expect(editor).toHaveValue("Shared draft note from top action.");

    await footerMark.click();
    await expect(overview).toHaveAttribute("data-section-state", "reviewed");
    await expect(topPill).toHaveText("Reviewed");
    await expect(footerMark).toHaveText("Mark Unreviewed");
    await expect(footerMark).toHaveAttribute("aria-pressed", "true");
    await expect(footerMark).toHaveCSS("background-color", "rgb(35, 99, 60)");
    const footerBeforeContent = await footerMark.evaluate(
      (el) => getComputedStyle(el, "::before").content,
    );
    expect(footerBeforeContent).toContain("\u2713");
    await expect(
      page.getByRole("button", { name: "Mark Unreviewed", exact: true }),
    ).toBeVisible();

    const deepDetailsMark = page.locator(
      'section.review-section[data-section-key*="Deep Details"] [data-mark-section]',
    );
    await deepDetailsMark.click();
    const fileMark = page.locator("[data-mark-file-reviewed]");
    await expect(fileMark).toHaveAttribute("aria-pressed", "true");
    await expect(fileMark).toHaveCSS("background-color", "rgb(35, 99, 60)");
    const fileBeforeContent = await fileMark.evaluate(
      (el) => getComputedStyle(el, "::before").content,
    );
    expect(fileBeforeContent).toContain("\u2713");

    await runGit(reviewFixture.repoDir, ["checkout", "-b", `frozen-${viewport.width}`]);
    await expect(page.locator('.review-banner[data-banner-kind="branch"]')).toBeVisible();
    await expect(topAdd).toBeDisabled();
    await expect(bottomAdd).toBeDisabled();
    await expect(footerMark).toBeDisabled();
  });
}
