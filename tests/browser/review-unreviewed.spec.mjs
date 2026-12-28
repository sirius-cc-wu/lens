import { writeFile } from "node:fs/promises";
import { join } from "node:path";

import { expect, test } from "@playwright/test";

import { runGit, startReviewFixture } from "./review-fixture.mjs";

function makeLongSection(heading, marker, lineCount, explicitId) {
  const headingLine = explicitId ? `# ${heading} {#${explicitId}}` : `# ${heading}`;
  const lines = [headingLine, ""];
  for (let i = 1; i <= lineCount; i += 1) {
    lines.push(`${marker} paragraph line ${i} for unreviewed filter verification.`);
  }
  lines.push("");
  return lines.join("\n");
}

test("reviewed_section_then_recedes_while_unreviewed_and_updated_stay_crisp", async ({ page }) => {
  const baseSpec = [
    makeLongSection("Alpha", "Alpha base", 8),
    makeLongSection("Beta", "Beta base", 8),
    makeLongSection("Gamma", "Gamma base", 8),
  ].join("\n");
  const featureSpec = [
    makeLongSection("Alpha", "Alpha base", 8),
    makeLongSection("Beta", "Beta changed", 8),
    makeLongSection("Gamma", "Gamma base", 8),
  ].join("\n");
  const updatedSpec = [
    makeLongSection("Alpha", "Alpha base", 8),
    makeLongSection("Beta", "Beta changed again", 8),
    makeLongSection("Gamma", "Gamma base", 8),
  ].join("\n");

  const fixture = await startReviewFixture({
    tempPrefix: "lens-review-unreviewed-hierarchy-",
    baseFiles: { "docs/spec.md": baseSpec },
    featureFiles: { "docs/spec.md": featureSpec },
  });
  try {
    await page.goto(fixture.session.url);
    await page.locator('.review-file-link[data-file-path="docs/spec.md"]').click();

    const alpha = page.locator('section.review-section[data-section-key*="Alpha"]');
    const beta = page.locator('section.review-section[data-section-key*="Beta"]');
    const gamma = page.locator('section.review-section[data-section-key*="Gamma"]');

    await expect(alpha).toHaveAttribute("data-base-status", "unchanged");
    await expect(alpha).toHaveCSS("opacity", "1");
    await expect(alpha.locator(".review-section-body")).toHaveCSS("opacity", "1");
    await expect(beta).toHaveCSS("opacity", "1");
    await expect(beta.locator(".review-section-body")).toHaveCSS("opacity", "1");

    const alphaPill = alpha.locator("[data-section-status-pill]");
    const betaPill = beta.locator("[data-section-status-pill]");
    await expect(alphaPill).toHaveCSS("background-color", "rgb(243, 224, 205)");
    await expect(alphaPill).toHaveCSS("color", "rgb(124, 53, 19)");

    await beta.getByRole("button", { name: "Mark Reviewed" }).click();
    await expect(beta).toHaveAttribute("data-section-state", "reviewed");
    await expect(betaPill).toHaveCSS("background-color", "rgba(0, 0, 0, 0)");
    await expect(betaPill).toHaveCSS("color", "rgb(70, 115, 87)");
    await beta.getByRole("button", { name: "Mark Unreviewed" }).blur();
    await alpha.hover();
    await expect(beta.locator(".review-section-body")).toHaveCSS("opacity", "0.65");

    await beta.hover();
    await expect(beta.locator(".review-section-body")).toHaveCSS("opacity", "1");

    await alpha.hover();
    await expect(beta.locator(".review-section-body")).toHaveCSS("opacity", "0.65");

    await writeFile(join(fixture.repoDir, "docs/spec.md"), updatedSpec);
    await runGit(fixture.repoDir, ["add", "-A"]);
    await runGit(fixture.repoDir, ["commit", "-m", "edit beta after reviewed"]);

    const applyBtn = page.getByRole("button", { name: "Apply & Stay Here" });
    await expect(applyBtn).toBeVisible();
    await applyBtn.click();

    await expect(beta).toHaveAttribute("data-section-state", "updated");
    await expect(beta.locator(".review-section-body")).toHaveCSS("opacity", "1");
    await expect(betaPill).toHaveCSS("background-color", "rgb(248, 232, 200)");
    await expect(betaPill).toHaveCSS("color", "rgb(110, 69, 0)");
    await expect(gamma).toHaveAttribute("data-base-status", "unchanged");
    await expect(gamma.locator(".review-section-body")).toHaveCSS("opacity", "1");
  } finally {
    await fixture.stop();
  }
});

test("unreviewed_only_filter_then_hides_reviewed_shows_empty_notice_and_resets_on_navigation", async ({
  page,
}) => {
  const fixture = await startReviewFixture({
    tempPrefix: "lens-review-unreviewed-filter-",
    baseFiles: {
      "docs/one.md": "# One\n\nBody one.\n\n# Two\n\nBody two.\n",
      "docs/two.md": "# Other\n\nOther body.\n",
    },
    featureFiles: {
      "docs/one.md": "# One\n\nBody one updated.\n\n# Two\n\nBody two updated.\n",
      "docs/two.md": "# Other\n\nOther body updated.\n",
    },
  });
  try {
    await page.goto(fixture.session.url);
    await page.locator('.review-file-link[data-file-path="docs/one.md"]').click();

    const one = page.locator('section.review-section[data-section-key*="One"]');
    const two = page.locator('section.review-section[data-section-key*="Two"]');
    const toggleBtn = page.locator("[data-unreviewed-only-toggle]");
    const nextBtn = page.locator("[data-next-unreviewed-btn]");
    const emptyNotice = page.locator("[data-unreviewed-empty]");

    await expect(toggleBtn).toHaveAttribute("aria-pressed", "false");
    await expect(nextBtn).toBeEnabled();

    await one.getByRole("button", { name: "Mark Reviewed" }).click();
    await expect(one).toHaveAttribute("data-section-state", "reviewed");

    await toggleBtn.click();
    await expect(toggleBtn).toHaveAttribute("aria-pressed", "true");
    await expect(one).toBeHidden();
    await expect(two).toBeVisible();
    await expect(emptyNotice).toHaveCount(0);

    await two.getByRole("button", { name: "Mark Reviewed" }).click();
    await expect(two).toHaveAttribute("data-section-state", "reviewed");
    await expect(two).toBeHidden();
    await expect(nextBtn).toBeDisabled();
    await expect(emptyNotice).toBeVisible();
    await expect(emptyNotice).toContainText("All sections in this file are reviewed.");

    await emptyNotice.locator("[data-show-all-sections-btn]").click();
    await expect(toggleBtn).toHaveAttribute("aria-pressed", "false");
    await expect(emptyNotice).toHaveCount(0);
    await expect(one).toBeVisible();
    await expect(two).toBeVisible();

    await toggleBtn.click();
    await expect(toggleBtn).toHaveAttribute("aria-pressed", "true");
    await expect(emptyNotice).toBeVisible();

    await page.locator('.review-file-link[data-file-path="docs/two.md"]').click();
    await expect(page.locator("#review-file-title")).toHaveText("docs/two.md");
    await expect(toggleBtn).toHaveAttribute("aria-pressed", "false");
    await expect(emptyNotice).toHaveCount(0);
    await expect(page.locator('section.review-section[data-section-key*="Other"]')).toBeVisible();
  } finally {
    await fixture.stop();
  }
});

test("next_unreviewed_button_then_jumps_wraps_avoids_skipping_and_disables_when_done", async ({
  page,
}) => {
  const doc = [
    makeLongSection("First", "First section", 28),
    makeLongSection("Second", "Second section", 28),
    makeLongSection("Third", "Third section", 28),
  ].join("\n");

  const fixture = await startReviewFixture({
    tempPrefix: "lens-review-next-unreviewed-",
    baseFiles: { "README.md": "# Fixture\n" },
    featureFiles: { "docs/long.md": doc },
  });
  try {
    await page.goto(fixture.session.url);
    await page.locator('.review-file-link[data-file-path="docs/long.md"]').click();

    const first = page.locator('section.review-section[data-section-key*="First"]');
    const second = page.locator('section.review-section[data-section-key*="Second"]');
    const third = page.locator('section.review-section[data-section-key*="Third"]');
    const nextBtn = page.locator("[data-next-unreviewed-btn]");

    const checkClearance = async (keyPart) => {
      const metrics = await page.evaluate((part) => {
        const sticky = document.getElementById("review-sticky-top").getBoundingClientRect();
        const section = document
          .querySelector(`section.review-section[data-section-key*="${part}"]`)
          .getBoundingClientRect();
        return { stickyBottom: sticky.bottom, sectionTop: section.top };
      }, keyPart);
      expect(metrics.sectionTop).toBeGreaterThanOrEqual(metrics.stickyBottom - 1);
    };

    await nextBtn.click();
    await expect(first).toBeFocused();
    await checkClearance("First");

    await nextBtn.click();
    await expect(second).toBeFocused();
    await checkClearance("Second");

    await nextBtn.click();
    await expect(third).toBeFocused();
    await checkClearance("Third");

    await nextBtn.click();
    await expect(first).toBeFocused();
    await checkClearance("First");

    await first.getByRole("button", { name: "Mark Reviewed" }).click();
    await expect(first).toHaveAttribute("data-section-state", "reviewed");

    await nextBtn.click();
    await expect(second).toBeFocused();
    await checkClearance("Second");

    await second.getByRole("button", { name: "Mark Reviewed" }).click();
    await third.getByRole("button", { name: "Mark Reviewed" }).click();
    await expect(nextBtn).toBeDisabled();
  } finally {
    await fixture.stop();
  }
});

test("unreviewed_only_with_changed_only_apply_and_hash_then_composes_preserves_and_reveals", async ({
  page,
}) => {
  const baseSpec = [
    makeLongSection("Intro", "Intro base", 20, "intro"),
    makeLongSection("Changed", "Changed base", 20, "changed"),
    makeLongSection("Outro", "Outro base", 20, "outro"),
  ].join("\n");
  const featureSpec = [
    makeLongSection("Intro", "Intro base", 20, "intro"),
    makeLongSection("Changed", "Changed feature", 20, "changed"),
    makeLongSection("Outro", "Outro base", 20, "outro"),
  ].join("\n");
  const updatedFeatureSpec = [
    makeLongSection("Intro", "Intro base", 20, "intro"),
    makeLongSection("Changed", "Changed feature again", 20, "changed"),
    makeLongSection("Outro", "Outro base", 20, "outro"),
  ].join("\n");

  const fixture = await startReviewFixture({
    tempPrefix: "lens-review-unreviewed-compose-",
    baseFiles: {
      "docs/spec.md": baseSpec,
    },
    featureFiles: {
      "docs/spec.md": featureSpec,
      "docs/empty.md": "",
      "src/lib.rs": "pub fn answer() -> usize { 42 }\n",
    },
  });
  try {
    await page.goto(fixture.session.url);
    await page.locator('.review-file-link[data-file-path="docs/spec.md"]').click();

    const intro = page.locator('section.review-section[data-section-key*="Intro"]');
    const changed = page.locator('section.review-section[data-section-key*="Changed"]');
    const outro = page.locator('section.review-section[data-section-key*="Outro"]');
    const changedOnlyBtn = page.locator("[data-changed-only-toggle]");
    const unreviewedOnlyBtn = page.locator("[data-unreviewed-only-toggle]");
    const nextUnreviewedBtn = page.locator("[data-next-unreviewed-btn]");
    const emptyNotice = page.locator("[data-unreviewed-empty]");

    await expect(changedOnlyBtn).toBeVisible();
    await expect(unreviewedOnlyBtn).toBeVisible();

    const buttonOrder = await page.evaluate(() => {
      const wrap = document.getElementById("review-file-meta-wrap");
      return Array.from(wrap.querySelectorAll("button")).map((btn) => btn.textContent.trim());
    });
    expect(buttonOrder).toEqual([
      "Changed Only",
      "Next Changed",
      "Unreviewed Only",
      "Next Unreviewed",
      "Mark File Reviewed",
    ]);

    await changedOnlyBtn.click();
    await unreviewedOnlyBtn.click();
    await expect(changedOnlyBtn).toHaveAttribute("aria-pressed", "true");
    await expect(unreviewedOnlyBtn).toHaveAttribute("aria-pressed", "true");
    await expect(intro).toBeHidden();
    await expect(outro).toBeHidden();
    await expect(changed).toBeVisible();

    await changed.getByRole("button", { name: "Mark Reviewed" }).click();
    await expect(changed).toHaveAttribute("data-section-state", "reviewed");
    await expect(changed).toBeHidden();
    await expect(nextUnreviewedBtn).toBeDisabled();
    await expect(emptyNotice).toBeVisible();
    await expect(emptyNotice).toContainText("No changed sections remain unreviewed.");

    const scrollBeforeNextChanged = await page.evaluate(() => window.scrollY);
    await page.locator("[data-next-changed-btn]").click();
    await expect.poll(() => page.evaluate(() => window.scrollY)).toBe(scrollBeforeNextChanged);

    await emptyNotice.locator("[data-show-all-sections-btn]").click();
    await expect(changedOnlyBtn).toHaveAttribute("aria-pressed", "false");
    await expect(unreviewedOnlyBtn).toHaveAttribute("aria-pressed", "false");
    await expect(emptyNotice).toHaveCount(0);
    await expect(intro).toBeVisible();
    await expect(changed).toBeVisible();
    await expect(outro).toBeVisible();

    await unreviewedOnlyBtn.click();
    await expect(changed).toBeHidden();
    await expect(unreviewedOnlyBtn).toHaveAttribute("aria-pressed", "true");

    await writeFile(join(fixture.repoDir, "docs/spec.md"), updatedFeatureSpec);
    await runGit(fixture.repoDir, ["add", "-A"]);
    await runGit(fixture.repoDir, ["commit", "-m", "update changed while unreviewed only active"]);

    const applyBtn = page.getByRole("button", { name: "Apply & Stay Here" });
    await expect(applyBtn).toBeVisible();
    await applyBtn.click();
    await expect(unreviewedOnlyBtn).toHaveAttribute("aria-pressed", "true");
    await expect(changed).toContainText("Changed feature again");
    await expect(changed).toHaveAttribute("data-section-state", "updated");
    await expect(changed).toBeVisible();

    await changed.getByRole("button", { name: "Mark Reviewed" }).click();
    await expect(changed).toBeHidden();

    await page.evaluate(() => {
      window.location.hash = "#changed";
    });
    await expect(unreviewedOnlyBtn).toHaveAttribute("aria-pressed", "false");
    await expect(changed).toBeVisible();

    await page.locator('.review-file-link[data-file-path="docs/empty.md"]').click();
    await expect(page.locator("#review-file-title")).toHaveText("docs/empty.md");
    await expect(page.locator("[data-unreviewed-only-toggle]")).toHaveCount(0);
    await expect(page.locator("[data-next-unreviewed-btn]")).toHaveCount(0);

    await page.locator('.review-file-link[data-file-path="src/lib.rs"]').click();
    await expect(page.locator("#review-file-title")).toHaveText("src/lib.rs");
    await expect(page.locator("[data-unreviewed-only-toggle]")).toHaveCount(0);
    await expect(page.locator("[data-next-unreviewed-btn]")).toHaveCount(0);
  } finally {
    await fixture.stop();
  }
});

test("unreviewed_only_mark_reviewed_then_next_unreviewed_lands_on_second", async ({ page }) => {
  const doc = [
    makeLongSection("First", "First section", 28),
    makeLongSection("Second", "Second section", 28),
    makeLongSection("Third", "Third section", 28),
  ].join("\n");

  const fixture = await startReviewFixture({
    tempPrefix: "lens-review-next-unreviewed-cursor-",
    baseFiles: { "README.md": "# Fixture\n" },
    featureFiles: { "docs/long.md": doc },
  });
  try {
    await page.goto(fixture.session.url);
    await page.locator('.review-file-link[data-file-path="docs/long.md"]').click();

    const first = page.locator('section.review-section[data-section-key*="First"]');
    const second = page.locator('section.review-section[data-section-key*="Second"]');
    const toggleBtn = page.locator("[data-unreviewed-only-toggle]");
    const nextBtn = page.locator("[data-next-unreviewed-btn]");

    await toggleBtn.click();
    await expect(toggleBtn).toHaveAttribute("aria-pressed", "true");

    await nextBtn.click();
    await expect(first).toBeFocused();

    await first.getByRole("button", { name: "Mark Reviewed" }).click();
    await expect(first).toBeHidden();

    await nextBtn.click();
    await expect(second).toBeFocused();
  } finally {
    await fixture.stop();
  }
});

test("changed_and_unreviewed_only_mark_reviewed_then_next_changed_lands_on_second", async ({
  page,
}) => {
  const baseSpec = [
    makeLongSection("C1", "C1 base", 24),
    makeLongSection("C2", "C2 base", 24),
    makeLongSection("C3", "C3 base", 24),
  ].join("\n");
  const featureSpec = [
    makeLongSection("C1", "C1 changed", 24),
    makeLongSection("C2", "C2 changed", 24),
    makeLongSection("C3", "C3 changed", 24),
  ].join("\n");

  const fixture = await startReviewFixture({
    tempPrefix: "lens-review-next-changed-cursor-",
    baseFiles: { "docs/spec.md": baseSpec },
    featureFiles: { "docs/spec.md": featureSpec },
  });
  try {
    await page.goto(fixture.session.url);
    await page.locator('.review-file-link[data-file-path="docs/spec.md"]').click();

    const c1 = page.locator('section.review-section[data-section-key*="C1"]');
    const c2 = page.locator('section.review-section[data-section-key*="C2"]');
    const changedOnlyBtn = page.locator("[data-changed-only-toggle]");
    const unreviewedOnlyBtn = page.locator("[data-unreviewed-only-toggle]");
    const nextChangedBtn = page.locator("[data-next-changed-btn]");

    await changedOnlyBtn.click();
    await unreviewedOnlyBtn.click();
    await expect(changedOnlyBtn).toHaveAttribute("aria-pressed", "true");
    await expect(unreviewedOnlyBtn).toHaveAttribute("aria-pressed", "true");

    await nextChangedBtn.click();
    await expect(c1).toBeFocused();

    await c1.getByRole("button", { name: "Mark Reviewed" }).click();
    await expect(c1).toBeHidden();

    await nextChangedBtn.click();
    await expect(c2).toBeFocused();
  } finally {
    await fixture.stop();
  }
});

test("mobile_viewport_at_scroll_top_then_next_unreviewed_lands_on_first", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  const doc = [
    makeLongSection("First", "First section", 28),
    makeLongSection("Second", "Second section", 28),
    makeLongSection("Third", "Third section", 28),
  ].join("\n");

  const fixture = await startReviewFixture({
    tempPrefix: "lens-review-next-unreviewed-mobile-",
    baseFiles: { "README.md": "# Fixture\n" },
    featureFiles: { "docs/long.md": doc },
  });
  try {
    await page.goto(fixture.session.url);
    await page.locator("[data-mobile-drawer-toggle]").click();
    await page.locator('.review-file-link[data-file-path="docs/long.md"]').click();
    await expect(page.locator("#review-file-title")).toHaveText("docs/long.md");

    await page.evaluate(() => window.scrollTo(0, 0));
    await expect.poll(() => page.evaluate(() => window.scrollY)).toBe(0);

    const first = page.locator('section.review-section[data-section-key*="First"]');
    const nextBtn = page.locator("[data-next-unreviewed-btn]");

    await nextBtn.click();
    await expect(first).toBeFocused();
  } finally {
    await fixture.stop();
  }
});
