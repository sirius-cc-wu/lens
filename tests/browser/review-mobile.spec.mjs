import { writeFile } from "node:fs/promises";
import { join } from "node:path";

import { expect, test as base } from "@playwright/test";

import { runGit, startReviewFixture } from "./review-fixture.mjs";

function buildLongSpec() {
  const paragraphs = [];
  for (let i = 1; i <= 28; i += 1) {
    paragraphs.push(
      `Paragraph ${i}: Persistent sticky headers, responsive drawers, and bottom section footers keep navigation predictable on long specifications.`,
    );
  }
  return [
    "# Overview",
    "",
    ...paragraphs.slice(0, 14),
    "",
    "# Deep Details",
    "",
    ...paragraphs.slice(14),
    "",
  ].join("\n");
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
        "src/lib.rs": "pub fn alpha() {}\npub fn beta() {}\n",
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

  const heightBefore = await stickyTop.evaluate((el) => el.getBoundingClientRect().height);
  await page.evaluate(() => window.scrollTo(0, 200));
  await expect(stickyTop).toHaveClass(/is-header-hidden/);
  const heightHidden = await stickyTop.evaluate((el) => el.getBoundingClientRect().height);
  expect(heightHidden).toBeCloseTo(heightBefore, 1);

  const scrollBeforeUp = await page.evaluate(() => window.scrollY);
  await page.evaluate(() => window.scrollTo(0, 120));
  await expect(stickyTop).not.toHaveClass(/is-header-hidden/);

  await page.evaluate(() => window.scrollTo(0, 320));
  await expect(stickyTop).toHaveClass(/is-header-hidden/);
  const overview = page.locator('section.review-section[data-section-key*="Overview"]');
  const scrollBeforeFocus = await page.evaluate(() => window.scrollY);
  await overview.locator('[data-add-section-comment="bottom"]').click();
  await expect(stickyTop).not.toHaveClass(/is-header-hidden/);
  await expect(overview.locator("textarea[data-draft-key]")).toBeFocused();
  const scrollAfterFocus = await page.evaluate(() => window.scrollY);
  expect(scrollAfterFocus).toBeGreaterThanOrEqual(0);
  expect(scrollBeforeFocus).toBe(320);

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
  const stackRects = await page.evaluate(() => {
    const banner = document.querySelector('.review-banner[data-banner-kind="update"]');
    const header = document.getElementById("review-file-header");
    return {
      bannerBottom: banner.getBoundingClientRect().bottom,
      headerTop: header.getBoundingClientRect().top,
    };
  });
  expect(stackRects.bannerBottom).toBeLessThanOrEqual(stackRects.headerTop + 1);
  const anchorAfterBanner = await anchorParagraph.evaluate((el) => el.getBoundingClientRect().top);
  expect(Math.abs(anchorAfterBanner - anchorBeforeBanner)).toBeLessThanOrEqual(2);
  expect(scrollBeforeUp).toBe(200);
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
    await expect(topPill).toHaveText("Unreviewed");

    await topAdd.click();
    await expect(overview.locator("form[data-comment-form]")).toHaveCount(1);
    const editor = overview.locator("textarea[data-draft-key]");
    await expect(editor).toBeFocused();
    await editor.fill("Shared draft note from top action.");

    const orderOk = await overview.evaluate((sectionEl) => {
      const footerEl = sectionEl.querySelector(".review-section-footer");
      const commentsEl = sectionEl.querySelector(".review-section-comments");
      return Boolean(
        footerEl &&
          commentsEl &&
          (footerEl.compareDocumentPosition(commentsEl) & Node.DOCUMENT_POSITION_FOLLOWING) !== 0,
      );
    });
    expect(orderOk).toBe(true);

    await bottomAdd.click();
    await expect(overview.locator("form[data-comment-form]")).toHaveCount(1);
    await expect(editor).toBeFocused();
    await expect(editor).toHaveValue("Shared draft note from top action.");

    await footerMark.click();
    await expect(overview).toHaveAttribute("data-section-state", "reviewed");
    await expect(topPill).toHaveText("Reviewed");
    await expect(footerMark).toHaveText("Mark Unreviewed");
    await expect(footerMark).toHaveAttribute("aria-pressed", "true");

    await runGit(reviewFixture.repoDir, ["checkout", "-b", `frozen-${viewport.width}`]);
    await expect(page.locator('.review-banner[data-banner-kind="branch"]')).toBeVisible();
    await expect(topAdd).toBeDisabled();
    await expect(bottomAdd).toBeDisabled();
    await expect(footerMark).toBeDisabled();
  });
}
