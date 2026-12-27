import { unlink, writeFile } from "node:fs/promises";
import { join } from "node:path";

import { expect, test as base } from "@playwright/test";

import { runGit, startReviewFixture } from "./review-fixture.mjs";

const test = base.extend({
  reviewFixture: async ({}, use) => {
    const fixture = await startReviewFixture({
      tempPrefix: "lens-review-resolve-",
      baseFiles: {
        "README.md": "# Fixture\n\nBase readme.\n",
        "src/service.rs": "pub fn start() {}\n",
      },
      featureFiles: {
        "docs/requirements/auth.md": [
          "# Overview",
          "",
          "Initial overview.",
          "",
          "# Rules",
          "",
          "Rule details.",
          "",
        ].join("\n"),
        "src/service.rs": "pub fn start() {}\npub fn handle() {}\npub fn stop() {}\n",
      },
    });
    try {
      await use(fixture);
    } finally {
      await fixture.stop();
    }
  },
});

test("resolve_and_reopen_published_section_and_line_comments_then_persist_across_reload", async ({
  page,
  reviewFixture,
}) => {
  await page.goto(reviewFixture.session.url);

  await page.locator('.review-file-link[data-file-path="docs/requirements/auth.md"]').click();
  const rulesSection = page.locator('section.review-section[data-section-key*="Rules"]');
  await rulesSection.getByRole("button", { name: "Add Comment" }).click();
  await rulesSection.locator("textarea[data-draft-key]").fill("Section comment to resolve.");
  await rulesSection.getByRole("button", { name: "Save Draft" }).click();
  await rulesSection.getByRole("button", { name: "Publish for Agent" }).click();

  const secCard = rulesSection.locator(".review-comment-card");
  await expect(secCard).toHaveAttribute("data-comment-state", "published");
  await secCard.getByRole("button", { name: "Resolve" }).click();

  await expect(rulesSection.locator(".review-comment-card")).toHaveCount(0);
  const secResolvedToggle = page.getByRole("button", { name: "Show Resolved (1)" });
  await expect(secResolvedToggle).toHaveAttribute("aria-expanded", "false");
  await expect(page.locator("[data-resolved-list]")).toBeHidden();

  await page.locator('.review-file-link[data-file-path="src/service.rs"]').click();
  await page.locator("tr#L2 td.line-num a").click();
  const lineForm = page.locator(".review-line-comments-row form");
  await lineForm.locator("textarea[data-draft-key]").fill("Line comment to resolve.");
  await lineForm.getByRole("button", { name: "Save Draft" }).click();
  await page.locator(".review-line-comments-row").getByRole("button", { name: "Publish for Agent" }).click();

  const lineCard = page.locator(".review-line-comments-row .review-comment-card");
  await lineCard.getByRole("button", { name: "Resolve" }).click();
  await expect(page.locator(".review-line-comments-row")).toHaveCount(0);
  const lineResolvedToggle = page.getByRole("button", { name: "Show Resolved (1)" });
  await expect(lineResolvedToggle).toBeVisible();

  await page.reload();
  await expect(page.getByRole("button", { name: "Show Resolved (1)" })).toBeVisible();
  await page.getByRole("button", { name: "Show Resolved (1)" }).click();
  await expect(page.locator("[data-resolved-list] .review-comment-card")).toContainText(
    "Line comment to resolve.",
  );
  await page.locator("[data-resolved-list]").getByRole("button", { name: "Reopen" }).click();
  await expect(page.locator(".review-line-comments-row .review-comment-card")).toContainText(
    "Line comment to resolve.",
  );
  await expect(page.locator("[data-resolved-panel]")).toHaveCount(0);

  await page.locator(".review-line-comments-row .review-comment-card").getByRole("button", { name: "Resolve" }).click();
  const recollapsedToggle = page.getByRole("button", { name: "Show Resolved (1)" });
  await expect(recollapsedToggle).toHaveAttribute("aria-expanded", "false");
  await expect(page.locator("[data-resolved-list]")).toBeHidden();
  await recollapsedToggle.click();
  await page.locator("[data-resolved-list]").getByRole("button", { name: "Reopen" }).click();
  await expect(page.locator(".review-line-comments-row .review-comment-card")).toContainText(
    "Line comment to resolve.",
  );

  await page.locator('.review-file-link[data-file-path="docs/requirements/auth.md"]').click();
  await page.getByRole("button", { name: "Show Resolved (1)" }).click();
  await page.locator("[data-resolved-list]").getByRole("button", { name: "Reopen" }).click();
  await expect(
    page.locator('section.review-section[data-section-key*="Rules"] .review-comment-card'),
  ).toContainText("Section comment to resolve.");
});

test("resolved_orphaned_comments_on_deleted_section_and_file_then_hide_sidebar_badge_and_stay_reopenable", async ({
  page,
  reviewFixture,
}) => {
  await page.goto(reviewFixture.session.url);

  await page.locator('.review-file-link[data-file-path="docs/requirements/auth.md"]').click();
  const rulesSection = page.locator('section.review-section[data-section-key*="Rules"]');
  await rulesSection.getByRole("button", { name: "Add Comment" }).click();
  await rulesSection.locator("textarea[data-draft-key]").fill("Orphaned section note.");
  await rulesSection.getByRole("button", { name: "Save Draft" }).click();
  await rulesSection.getByRole("button", { name: "Publish for Agent" }).click();

  await page.locator('.review-file-link[data-file-path="src/service.rs"]').click();
  await page.getByRole("button", { name: "Add File Comment" }).click();
  await page.locator(".review-file-comments textarea[data-draft-key]").fill("Orphaned file note.");
  await page.locator(".review-file-comments").getByRole("button", { name: "Save Draft" }).click();
  await page.locator(".review-file-comments").getByRole("button", { name: "Publish for Agent" }).click();

  await writeFile(
    join(reviewFixture.repoDir, "docs/requirements/auth.md"),
    "# Overview\n\nRules section removed.\n",
  );
  await unlink(join(reviewFixture.repoDir, "src/service.rs"));

  const updateBanner = page.locator('.review-banner[data-banner-kind="update"]');
  await expect(updateBanner).toBeVisible();
  await updateBanner.getByRole("button", { name: "Apply & Stay Here" }).click();

  const authLink = page.locator('.review-file-link[data-file-path="docs/requirements/auth.md"]');
  const serviceLink = page.locator('.review-file-link[data-file-path="src/service.rs"]');
  await expect(authLink).toContainText("1 orphaned");
  await expect(serviceLink).toContainText("1 orphaned");

  await page.locator(".review-orphaned-panel").getByRole("button", { name: "Resolve" }).click();
  await expect(page.locator(".review-orphaned-panel")).toHaveCount(0);
  await expect(serviceLink).not.toContainText("orphaned");

  const serviceResolvedToggle = page.getByRole("button", { name: "Show Resolved (1)" });
  await serviceResolvedToggle.click();
  await expect(serviceResolvedToggle).toHaveAttribute("aria-expanded", "true");
  await expect(page.locator("[data-resolved-list] .review-comment-card")).toContainText(
    "Orphaned file note.",
  );
  await expect(
    page.locator("[data-resolved-list] .review-comment-orphaned-badge"),
  ).toHaveText("orphaned");

  await page.locator("[data-resolved-list]").getByRole("button", { name: "Reopen" }).click();
  await expect(serviceLink).toContainText("1 orphaned");
  await expect(page.locator(".review-orphaned-panel")).toContainText("Orphaned file note.");

  await authLink.click();
  await expect(page.locator(".review-orphaned-panel")).toContainText("Orphaned section note.");
  await page.locator(".review-orphaned-panel").getByRole("button", { name: "Resolve" }).click();
  await expect(authLink).not.toContainText("orphaned");
  await page.getByRole("button", { name: "Show Resolved (1)" }).click();
  await expect(page.locator("[data-resolved-list]")).toContainText("Orphaned section note.");
});

test("cross_tab_state_synced_then_syncs_resolution_and_preserves_show_resolved_open_state", async ({
  context,
  reviewFixture,
}) => {
  const tabA = await context.newPage();
  const tabB = await context.newPage();
  await tabA.goto(reviewFixture.session.url);
  await tabB.goto(reviewFixture.session.url);

  await tabA.locator('.review-file-link[data-file-path="docs/requirements/auth.md"]').click();
  await tabB.locator('.review-file-link[data-file-path="docs/requirements/auth.md"]').click();

  const overviewA = tabA.locator('section.review-section[data-section-key*="Overview"]');
  const rulesA = tabA.locator('section.review-section[data-section-key*="Rules"]');
  await overviewA.getByRole("button", { name: "Add Comment" }).click();
  await overviewA.locator("textarea[data-draft-key]").fill("First note.");
  await overviewA.getByRole("button", { name: "Save Draft" }).click();
  await rulesA.getByRole("button", { name: "Add Comment" }).click();
  await rulesA.locator("textarea[data-draft-key]").fill("Second note.");
  await rulesA.getByRole("button", { name: "Save Draft" }).click();
  await tabA.getByRole("button", { name: "Publish All Drafts" }).click();

  const overviewB = tabB.locator('section.review-section[data-section-key*="Overview"]');
  const rulesB = tabB.locator('section.review-section[data-section-key*="Rules"]');
  await expect(overviewB.locator(".review-comment-card")).toContainText("First note.");
  await expect(rulesB.locator(".review-comment-card")).toContainText("Second note.");

  await overviewA.getByRole("button", { name: "Resolve" }).click();
  await expect(tabB.getByRole("button", { name: "Show Resolved (1)" })).toBeVisible();
  await tabB.getByRole("button", { name: "Show Resolved (1)" }).click();
  await expect(tabB.locator("[data-resolved-list]")).toBeVisible();
  await expect(tabB.locator("[data-resolved-list]")).toContainText("First note.");

  await rulesA.getByRole("button", { name: "Resolve" }).click();
  const toggleB = tabB.getByRole("button", { name: "Show Resolved (2)" });
  await expect(toggleB).toHaveAttribute("aria-expanded", "true");
  await expect(tabB.locator("[data-resolved-list]")).toBeVisible();
  await expect(tabB.locator("[data-resolved-list]")).toContainText("First note.");
  await expect(tabB.locator("[data-resolved-list]")).toContainText("Second note.");
});

test("branch_frozen_then_disables_resolve_and_reopen_controls", async ({
  page,
  reviewFixture,
}) => {
  await page.goto(reviewFixture.session.url);
  await page.locator('.review-file-link[data-file-path="docs/requirements/auth.md"]').click();

  const overview = page.locator('section.review-section[data-section-key*="Overview"]');
  const rules = page.locator('section.review-section[data-section-key*="Rules"]');
  await overview.getByRole("button", { name: "Add Comment" }).click();
  await overview.locator("textarea[data-draft-key]").fill("Open published note.");
  await overview.getByRole("button", { name: "Save Draft" }).click();
  await rules.getByRole("button", { name: "Add Comment" }).click();
  await rules.locator("textarea[data-draft-key]").fill("Resolved published note.");
  await rules.getByRole("button", { name: "Save Draft" }).click();
  await page.getByRole("button", { name: "Publish All Drafts" }).click();
  await rules.getByRole("button", { name: "Resolve" }).click();

  await page.getByRole("button", { name: "Show Resolved (1)" }).click();
  await expect(overview.getByRole("button", { name: "Resolve" })).toBeEnabled();
  await expect(page.locator("[data-resolved-list]").getByRole("button", { name: "Reopen" })).toBeEnabled();

  await runGit(reviewFixture.repoDir, ["checkout", "-b", "frozen-check"]);
  await expect(page.locator('.review-banner[data-banner-kind="branch"]')).toBeVisible();
  await expect(overview.getByRole("button", { name: "Resolve" })).toBeDisabled();
  await expect(
    page.locator("[data-resolved-list]").getByRole("button", { name: "Reopen" }),
  ).toBeDisabled();
});

test("export_modal_include_resolved_toggle_then_defaults_unchecked_and_updates_markdown_and_json", async ({
  page,
  reviewFixture,
}) => {
  await page.goto(reviewFixture.session.url);
  await page.locator('.review-file-link[data-file-path="docs/requirements/auth.md"]').click();

  const overview = page.locator('section.review-section[data-section-key*="Overview"]');
  const rules = page.locator('section.review-section[data-section-key*="Rules"]');
  await overview.getByRole("button", { name: "Add Comment" }).click();
  await overview.locator("textarea[data-draft-key]").fill("Still open item.");
  await overview.getByRole("button", { name: "Save Draft" }).click();
  await rules.getByRole("button", { name: "Add Comment" }).click();
  await rules.locator("textarea[data-draft-key]").fill("Already resolved item.");
  await rules.getByRole("button", { name: "Save Draft" }).click();
  await page.getByRole("button", { name: "Publish All Drafts" }).click();
  await rules.getByRole("button", { name: "Resolve" }).click();

  await page.getByRole("button", { name: "Export Review for Agent" }).click();
  const dialog = page.getByRole("dialog", { name: "Export Review for Agent" });
  const includeToggle = dialog.getByRole("checkbox", { name: "Include resolved" });
  const preview = dialog.locator("[data-export-preview]");

  await expect(includeToggle).not.toBeChecked();
  await expect(preview).toContainText("Still open item.");
  await expect(preview).not.toContainText("Already resolved item.");

  await includeToggle.check();
  await expect(preview).toContainText("Still open item.");
  await expect(preview).toContainText("Already resolved item.");

  await dialog.getByRole("button", { name: "JSON" }).click();
  await expect
    .poll(async () => {
      const text = (await preview.textContent()) || "";
      try {
        return JSON.parse(text).comments.map((c) => [c.body, c.resolved]);
      } catch {
        return null;
      }
    })
    .toEqual([
      ["Still open item.", false],
      ["Already resolved item.", true],
    ]);

  await includeToggle.uncheck();
  await expect
    .poll(async () => {
      const text = (await preview.textContent()) || "";
      try {
        return JSON.parse(text).comments.map((c) => [c.body, c.resolved]);
      } catch {
        return null;
      }
    })
    .toEqual([["Still open item.", false]]);
});
