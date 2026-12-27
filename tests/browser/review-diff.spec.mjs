import { writeFile } from "node:fs/promises";
import { join } from "node:path";

import { expect, test } from "@playwright/test";

import { runGit, startReviewFixture } from "./review-fixture.mjs";

function makeLongSection(heading, marker, lineCount) {
  const lines = [`# ${heading}`, ""];
  for (let i = 1; i <= lineCount; i += 1) {
    lines.push(`${marker} paragraph line ${i} for scrolling and base diff verification.`);
  }
  lines.push("");
  return lines.join("\n");
}

test("ex_10_1_and_10_6_modified_spec_highlights_navigates_filters_and_toggles_single_column_diff", async ({
  page,
}) => {
  const baseSpec = [
    makeLongSection("Intro", "Intro base", 22),
    makeLongSection("R5", "R5 base", 24),
    makeLongSection("Middle", "Middle base", 22),
    makeLongSection("OC-RW-3", "OC base", 20),
  ].join("\n");
  const featSpec = [
    makeLongSection("Intro", "Intro base", 22),
    makeLongSection("R5", "R5 changed", 24),
    makeLongSection("Middle", "Middle base", 22),
    makeLongSection("OC-RW-3", "OC changed", 20),
  ].join("\n");

  const fixture = await startReviewFixture({
    tempPrefix: "lens-review-diff-ex101-",
    baseFiles: { "docs/requirements/spec.md": baseSpec },
    featureFiles: { "docs/requirements/spec.md": featSpec },
  });
  try {
    await page.goto(fixture.session.url);
    await page.locator('.review-file-link[data-file-path="docs/requirements/spec.md"]').click();

    const intro = page.locator('section.review-section[data-section-key*="Intro"]');
    const r5 = page.locator('section.review-section[data-section-key*="R5"]');
    const middle = page.locator('section.review-section[data-section-key*="Middle"]');
    const oc = page.locator('section.review-section[data-section-key*="OC-RW-3"]');

    await expect(intro).toHaveAttribute("data-base-status", "unchanged");
    await expect(middle).toHaveAttribute("data-base-status", "unchanged");
    await expect(r5).toHaveAttribute("data-base-status", "modified");
    await expect(oc).toHaveAttribute("data-base-status", "modified");
    await expect(r5.locator(".review-base-badge")).toHaveText("Changed vs base");
    await expect(oc.locator(".review-base-badge")).toHaveText("Changed vs base");

    const introOpacity = await intro.evaluate((el) => window.getComputedStyle(el).opacity);
    expect(introOpacity).toBe("1");

    const nextChangedBtn = page.locator("[data-next-changed-btn]");
    await expect(nextChangedBtn).toBeVisible();
    await nextChangedBtn.click();
    await expect(r5).toBeFocused();
    await expect(nextChangedBtn).toBeVisible();

    await nextChangedBtn.click();
    await expect(oc).toBeFocused();

    await nextChangedBtn.click();
    await expect(r5).toBeFocused();

    const diffToggle = r5.locator("[data-section-diff-toggle]");
    await expect(diffToggle).toHaveText("Diff");
    await diffToggle.click();
    await expect(diffToggle).toHaveText("Rendered");
    await expect(diffToggle).toHaveAttribute("aria-pressed", "true");

    const diffTable = r5.locator(".review-diff-table");
    await expect(diffTable).toBeVisible();
    const firstLineCols = await diffTable.locator("tr.review-diff-line").first().locator("td").count();
    expect(firstLineCols).toBe(3);

    await r5.getByRole("button", { name: "Mark Reviewed" }).click();
    await expect(r5).toHaveAttribute("data-section-state", "reviewed");
    await r5.locator('[data-add-section-comment="bottom"]').click();
    await r5.locator("textarea[data-draft-key]").fill("Comment created in diff mode.");
    await r5.getByRole("button", { name: "Save Draft" }).click();
    await expect(r5.locator(".review-comment-card")).toContainText("Comment created in diff mode.");

    const changedOnlyBtn = page.locator("[data-changed-only-toggle]");
    await changedOnlyBtn.click();
    await expect(changedOnlyBtn).toHaveAttribute("aria-pressed", "true");
    await expect(intro).toBeHidden();
    await expect(middle).toBeHidden();
    await expect(r5).toBeVisible();
    await expect(oc).toBeVisible();
  } finally {
    await fixture.stop();
  }
});

test("ex_10_2_renamed_spec_compares_against_old_path", async ({ page }) => {
  const fixture = await startReviewFixture({
    tempPrefix: "lens-review-diff-ex102-",
    baseFiles: {
      "docs/old.md": "# Alpha\n\nStable.\n\n# Beta\n\nBefore.\n",
    },
    featureFiles: {
      "README.md": "# Fixture\n",
    },
  });
  try {
    await runGit(fixture.repoDir, ["mv", "docs/old.md", "docs/new.md"]);
    await writeFile(
      join(fixture.repoDir, "docs/new.md"),
      "# Alpha\n\nStable.\n\n# Beta\n\nAfter.\n",
    );
    await runGit(fixture.repoDir, ["add", "-A"]);
    await runGit(fixture.repoDir, ["commit", "-m", "rename and edit beta"]);

    await page.goto(fixture.session.url);
    await expect(page.getByRole("button", { name: "Apply & Stay Here" })).toBeVisible();
    await page.getByRole("button", { name: "Apply & Stay Here" }).click();
    await page.locator('.review-file-link[data-file-path="docs/new.md"]').click();

    await expect(
      page.locator('section.review-section[data-section-key*="Alpha"]'),
    ).toHaveAttribute("data-base-status", "unchanged");
    const beta = page.locator('section.review-section[data-section-key*="Beta"]');
    await expect(beta).toHaveAttribute("data-base-status", "modified");
    await expect(beta.locator(".review-base-badge")).toHaveText("Changed vs base");
  } finally {
    await fixture.stop();
  }
});

test("ex_10_3_added_spec_and_removed_only_edit_render_expected_badges_and_controls", async ({
  page,
}) => {
  const fixture = await startReviewFixture({
    tempPrefix: "lens-review-diff-ex103-",
    baseFiles: {
      "docs/removed-only.md":
        "# S1\n\nKeep 1.\n\n# S2\n\nKeep 2.\n\n# S3\n\nDeleted body.\n\n# S4\n\nKeep 4.\n",
    },
    featureFiles: {
      "docs/added.md": "# First\n\nNew one.\n\n# Second\n\nNew two.\n",
      "docs/removed-only.md": "# S1\n\nKeep 1.\n\n# S2\n\nKeep 2.\n\n# S4\n\nKeep 4.\n",
    },
  });
  try {
    await page.goto(fixture.session.url);

    await page.locator('.review-file-link[data-file-path="docs/added.md"]').click();
    const addedSections = page.locator("section.review-section");
    await expect(addedSections).toHaveCount(2);
    await expect(addedSections.nth(0)).toHaveAttribute("data-base-status", "added");
    await expect(addedSections.nth(1)).toHaveAttribute("data-base-status", "added");
    await expect(addedSections.nth(0).locator(".review-base-badge")).toHaveText("Added vs base");

    await page.locator('.review-file-link[data-file-path="docs/removed-only.md"]').click();
    await expect(page.locator("[data-changed-only-toggle]")).toBeVisible();
    await expect(page.locator("[data-next-changed-btn]")).toHaveCount(0);

    const removedDetails = page.locator("details.review-removed-sections");
    await expect(removedDetails).toBeVisible();
    await expect(removedDetails).not.toHaveAttribute("open", /.*/);
    await expect(removedDetails.locator("summary")).toHaveText("Removed sections from base (1)");
    await removedDetails.locator("summary").click();
    await expect(removedDetails).toContainText("Deleted body.");
    await expect(removedDetails.getByRole("button", { name: /Mark Reviewed/i })).toHaveCount(0);
    await expect(removedDetails.getByRole("button", { name: /Add Comment/i })).toHaveCount(0);
  } finally {
    await fixture.stop();
  }
});

test("ex_10_4_updated_accent_stays_distinct_from_changed_vs_base_after_apply", async ({
  page,
}) => {
  const fixture = await startReviewFixture({
    tempPrefix: "lens-review-diff-ex104-",
    baseFiles: {
      "docs/spec.md": "# One\n\nBase one.\n\n# Two\n\nBase two.\n",
    },
    featureFiles: {
      "docs/spec.md": "# One\n\nFeature one.\n\n# Two\n\nFeature two.\n",
    },
  });
  try {
    await page.goto(fixture.session.url);
    await page.locator('.review-file-link[data-file-path="docs/spec.md"]').click();

    const s1 = page.locator('section.review-section[data-section-key*="One"]');
    const s2 = page.locator('section.review-section[data-section-key*="Two"]');
    await s1.getByRole("button", { name: "Mark Reviewed" }).click();
    await expect(s1).toHaveAttribute("data-section-state", "reviewed");

    await writeFile(
      join(fixture.repoDir, "docs/spec.md"),
      "# One\n\nFeature one edited again.\n\n# Two\n\nFeature two.\n",
    );
    await runGit(fixture.repoDir, ["add", "-A"]);
    await runGit(fixture.repoDir, ["commit", "-m", "mid-review edit to s1"]);

    await expect(page.getByRole("button", { name: "Apply & Stay Here" })).toBeVisible();
    await page.getByRole("button", { name: "Apply & Stay Here" }).click();

    await expect(s1).toHaveAttribute("data-section-state", "updated");
    await expect(s2).toHaveAttribute("data-section-state", "unreviewed");
    await expect(s2).toHaveAttribute("data-base-status", "modified");

    const s1Border = await s1.evaluate((el) => window.getComputedStyle(el).borderLeftColor);
    const s2Border = await s2.evaluate((el) => window.getComputedStyle(el).borderLeftColor);
    expect(s1Border).not.toBe(s2Border);
  } finally {
    await fixture.stop();
  }
});

test("ex_10_5_binary_base_entry_renders_markdown_with_non_blocking_unavailable_notice", async ({
  page,
}) => {
  const fixture = await startReviewFixture({
    tempPrefix: "lens-review-diff-ex105-",
    baseFiles: {
      "docs/converted.md": Buffer.from([0x23, 0x00, 0x62, 0x69, 0x6e]),
    },
    featureFiles: {
      "docs/converted.md": "# Converted\n\nNow valid UTF-8 Markdown.\n",
    },
  });
  try {
    await page.goto(fixture.session.url);
    await page.locator('.review-file-link[data-file-path="docs/converted.md"]').click();

    const notice = page.locator("[data-base-diff-unavailable]");
    await expect(notice).toBeVisible();
    await expect(notice).toContainText("Base diff unavailable");
    await expect(page.locator("#review-document")).toContainText("Now valid UTF-8 Markdown.");
    await expect(page.locator("[data-changed-only-toggle]")).toHaveCount(0);
    await expect(page.locator("[data-next-changed-btn]")).toHaveCount(0);
    await expect(page.locator("[data-section-diff-toggle]")).toHaveCount(0);
  } finally {
    await fixture.stop();
  }
});
