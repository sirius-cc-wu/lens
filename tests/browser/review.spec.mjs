import { spawn } from "node:child_process";
import { once } from "node:events";
import { chmod, mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { join } from "node:path";

import { expect, test as base } from "@playwright/test";

const test = base.extend({
  reviewFixture: async ({}, use) => {
    const fixture = await startReviewFixture();
    try {
      await use(fixture);
    } finally {
      await fixture.stop();
    }
  },
});

test("docs_first_sidebar_relative_link_plantuml_toggle_and_mark_reviewed_then_persist_across_reload", async ({
  page,
  reviewFixture,
}) => {
  await page.goto(reviewFixture.session.url);
  const sidebarLinks = page.locator(".review-sidebar .review-file-link");
  await expect(sidebarLinks).toHaveCount(4);

  const orderedPaths = await sidebarLinks.evaluateAll((links) =>
    links.map((link) => link.dataset.filePath),
  );
  expect(orderedPaths).toEqual([
    "docs/requirements/auth.md",
    "docs/architecture/diagram.puml",
    "README.md",
    "src/service.rs",
  ]);

  await sidebarLinks.filter({ hasText: "docs/requirements/auth.md" }).click();
  await expect(page.locator("#review-file-title")).toHaveText("docs/requirements/auth.md");

  await page.getByRole("link", { name: "Glossary" }).click();
  await expect(page.locator("#review-file-title")).toHaveText("docs/glossary.md");
  await expect(sidebarLinks).toHaveCount(4);

  await sidebarLinks.filter({ hasText: "docs/architecture/diagram.puml" }).click();
  await expect(page.locator("#review-file-title")).toHaveText("docs/architecture/diagram.puml");
  await expect(page.getByRole("tab", { name: "Diagram" })).toHaveAttribute(
    "aria-selected",
    "true",
  );
  await page.getByRole("tab", { name: "Source" }).click();
  await expect(page.getByRole("tab", { name: "Source" })).toHaveAttribute(
    "aria-selected",
    "true",
  );
  await expect(page.locator('.puml-panel[data-puml-panel="source"] .source-table')).toBeVisible();

  await sidebarLinks.filter({ hasText: "docs/requirements/auth.md" }).click();
  const firstSection = page.locator('section.review-section[data-section-key*="Overview"]');
  await firstSection.getByRole("button", { name: "Mark Reviewed" }).click();
  await expect(firstSection).toHaveAttribute("data-section-state", "reviewed");

  await page.reload();
  const reloadedSection = page.locator('section.review-section[data-section-key*="Overview"]');
  await expect(reloadedSection).toHaveAttribute("data-section-state", "reviewed");
});

test("mid_review_commit_and_apply_then_preserves_open_details_and_unsaved_draft_and_flips_section_updated", async ({
  page,
  reviewFixture,
}) => {
  await page.goto(reviewFixture.session.url);
  await page.locator('.review-file-link[data-file-path="docs/requirements/auth.md"]').click();

  const overviewSection = page.locator('section.review-section[data-section-key*="Overview"]');
  const rulesSection = page.locator('section.review-section[data-section-key*="Rules"]');
  await overviewSection.getByRole("button", { name: "Mark Reviewed" }).click();
  await expect(overviewSection).toHaveAttribute("data-section-state", "reviewed");

  const disclosure = rulesSection.locator("details");
  await disclosure.locator("summary").click();
  await expect(disclosure).toHaveJSProperty("open", true);

  await rulesSection.getByRole("button", { name: "Add Comment" }).click();
  const draftBox = rulesSection.locator("textarea[data-draft-key]");
  await draftBox.fill("Unsaved draft thought on rules");

  await writeFile(
    join(reviewFixture.repoDir, "docs/requirements/auth.md"),
    [
      "# Overview",
      "",
      "Updated overview text committed mid-review.",
      "",
      "See [Glossary](../glossary.md).",
      "",
      "# Rules",
      "",
      "```plantuml",
      "@startuml",
      "Alice -> Bob: rule check",
      "@enduml",
      "```",
      "",
    ].join("\n"),
  );
  await runGit(reviewFixture.repoDir, ["add", "docs/requirements/auth.md"]);
  await runGit(reviewFixture.repoDir, ["commit", "-m", "update overview"]);

  const updateBanner = page.locator('.review-banner[data-banner-kind="update"]');
  await expect(updateBanner).toBeVisible();
  await expect(updateBanner).toContainText("New commit");
  await expect(disclosure).toHaveJSProperty("open", true);
  await expect(draftBox).toHaveValue("Unsaved draft thought on rules");

  await updateBanner.getByRole("button", { name: "Apply & Stay Here" }).click();
  await expect(updateBanner).toHaveCount(0);
  await expect(overviewSection).toHaveAttribute("data-section-state", "updated");
  await expect(rulesSection.locator("details")).toHaveJSProperty("open", true);
  await expect(rulesSection.locator("textarea[data-draft-key]")).toHaveValue(
    "Unsaved draft thought on rules",
  );
});

test("comments_publish_export_and_stop_reopen_then_detect_orphans_and_persist_state", async ({
  page,
  reviewFixture,
}) => {
  await page.goto(reviewFixture.session.url);

  await page.locator('.review-file-link[data-file-path="docs/requirements/auth.md"]').click();
  const rulesSection = page.locator('section.review-section[data-section-key*="Rules"]');
  await rulesSection.getByRole("button", { name: "Add Comment" }).click();
  await rulesSection.locator("select[data-severity-select]").selectOption("Blocker");
  await rulesSection.locator("textarea[data-draft-key]").fill("Clarify token rotation.");
  await rulesSection.getByRole("button", { name: "Save Draft" }).click();
  await expect(rulesSection.locator(".review-comment-card")).toContainText(
    "Clarify token rotation.",
  );

  await page.locator('.review-file-link[data-file-path="src/service.rs"]').click();
  await page.locator("tr#L2 td.line-num a").click();
  const lineForm = page.locator(".review-line-comments-row form");
  await lineForm.locator("select[data-severity-select]").selectOption("Question");
  await lineForm.locator("textarea[data-draft-key]").fill("Check error handling on line 2.");
  await lineForm.getByRole("button", { name: "Save Draft" }).click();
  await expect(page.locator(".review-comment-card")).toContainText(
    "Check error handling on line 2.",
  );

  const draftOnlyExport = await reviewFixture.exportComments(["--json"]);
  expect(draftOnlyExport.status).toBe(0);
  expect(JSON.parse(draftOnlyExport.stdout).comments).toEqual([]);

  await page.getByRole("button", { name: "Publish All Drafts" }).click();
  await expect(page.locator(".review-comment-state-published")).toBeVisible();

  const jsonExport = await reviewFixture.exportComments(["--json"]);
  expect(jsonExport.status).toBe(0);
  const exported = JSON.parse(jsonExport.stdout);
  expect(exported.schema_version).toBe(1);
  expect(exported.comments).toHaveLength(2);
  expect(exported.comments[0].severity).toBe("Blocker");
  expect(exported.comments[0].path).toBe("docs/requirements/auth.md");
  expect(exported.comments[0].anchor.path).toBeUndefined();
  expect(exported.comments[1].severity).toBe("Question");
  expect(exported.comments[1].path).toBe("src/service.rs");
  expect(exported.comments[1].anchor).toEqual({ kind: "lines", start_line: 2, end_line: 2 });

  const mdExport = await reviewFixture.exportComments(["--markdown"]);
  expect(mdExport.status).toBe(0);
  expect(mdExport.stdout).toContain("Clarify token rotation.");
  expect(mdExport.stdout).toContain("Check error handling on line 2.");

  await writeFile(
    join(reviewFixture.repoDir, "src/service.rs"),
    "pub fn start() {}\npub fn changed_line() {}\npub fn stop() {}\n",
  );
  await expect(page.locator('.review-banner[data-banner-kind="update"]')).toBeVisible();
  await page.getByRole("button", { name: "Apply & Stay Here" }).click();
  await expect(page.locator(".review-orphaned-panel")).toBeVisible();
  await expect(page.locator(".review-comment-orphaned-badge")).toHaveText("orphaned");

  await reviewFixture.stopService();
  const reopenedUrl = await reviewFixture.openReview();
  await page.goto(reopenedUrl);
  await page.locator('.review-file-link[data-file-path="src/service.rs"]').click();
  await expect(page.locator(".review-orphaned-panel")).toContainText(
    "Check error handling on line 2.",
  );

  const gitStatus = await runGit(reviewFixture.repoDir, ["status", "--porcelain"]);
  expect(gitStatus.trim()).toBe("M src/service.rs");
});

test("branch_switch_mid_session_then_shows_sticky_banner_and_switches_context_on_reload", async ({
  page,
  reviewFixture,
}) => {
  await page.goto(reviewFixture.session.url);
  await expect(page.locator("#review-branch")).toHaveText("refs/heads/feat");
  await page.locator('.review-file-link[data-file-path="docs/requirements/auth.md"]').click();
  await expect(page.locator("#review-file-title")).toHaveText("docs/requirements/auth.md");

  await runGit(reviewFixture.repoDir, ["checkout", "-b", "other-branch"]);
  const branchBanner = page.locator('.review-banner[data-banner-kind="branch"]');
  await expect(branchBanner).toBeVisible();
  await expect(branchBanner).toContainText(
    "Branch changed from refs/heads/feat to refs/heads/other-branch",
  );

  const conflictResponses = [];
  page.on("response", (response) => {
    if (response.status() === 409) {
      conflictResponses.push(response.url());
    }
  });

  await branchBanner.getByRole("button", { name: "Switch Review Context" }).click();
  await expect(branchBanner).toHaveCount(0);
  await expect(page.locator("#review-branch")).toHaveText("refs/heads/other-branch");
  await expect(page.locator("#review-file-title")).toHaveText("Select a file to review");
  await page.waitForTimeout(200);
  expect(conflictResponses).toEqual([]);
});

test("rapid_switch_context_clicks_then_sends_single_reload_request", async ({
  page,
  reviewFixture,
}) => {
  await page.goto(reviewFixture.session.url);
  await expect(page.locator("#review-branch")).toHaveText("refs/heads/feat");

  await runGit(reviewFixture.repoDir, ["checkout", "-b", "double-click-branch"]);
  const branchBanner = page.locator('.review-banner[data-banner-kind="branch"]');
  await expect(branchBanner).toBeVisible();

  let reloadRequests = 0;
  await page.route("**/review/context/reload", async (route) => {
    reloadRequests += 1;
    await new Promise((resolve) => setTimeout(resolve, 150));
    await route.continue();
  });

  const switchButton = branchBanner.getByRole("button", { name: "Switch Review Context" });
  await switchButton.evaluate((btn) => {
    btn.click();
    btn.click();
  });

  await expect(branchBanner).toHaveCount(0);
  await expect(page.locator("#review-branch")).toHaveText("refs/heads/double-click-branch");
  expect(reloadRequests).toBe(1);
});

test("section_and_file_toggle_mark_unmark_then_persist_and_sync_across_navigation", async ({
  page,
  reviewFixture,
}) => {
  await page.goto(reviewFixture.session.url);
  await page.locator('.review-file-link[data-file-path="docs/requirements/auth.md"]').click();

  const fileBtn = page.locator("[data-mark-file-reviewed]");
  const overview = page.locator('section.review-section[data-section-key*="Overview"]');
  const rules = page.locator('section.review-section[data-section-key*="Rules"]');
  const overviewBtn = overview.locator("[data-mark-section]");
  const rulesBtn = rules.locator("[data-mark-section]");

  await expect(fileBtn).toHaveText("Mark File Reviewed");
  await expect(fileBtn).toHaveAttribute("aria-pressed", "false");
  await expect(fileBtn).toBeEnabled();
  await expect(overviewBtn).toHaveText("Mark Reviewed");
  await expect(overviewBtn).toHaveAttribute("aria-pressed", "false");
  await expect(overviewBtn).toBeEnabled();

  await overviewBtn.click();
  await expect(overview).toHaveAttribute("data-section-state", "reviewed");
  await expect(overviewBtn).toHaveText("Mark Unreviewed");
  await expect(overviewBtn).toHaveAttribute("aria-pressed", "true");
  await expect(fileBtn).toHaveText("Mark File Reviewed");
  await expect(fileBtn).toHaveAttribute("aria-pressed", "false");

  await fileBtn.click();
  await expect(overview).toHaveAttribute("data-section-state", "reviewed");
  await expect(rules).toHaveAttribute("data-section-state", "reviewed");
  await expect(rulesBtn).toHaveText("Mark Unreviewed");
  await expect(rulesBtn).toHaveAttribute("aria-pressed", "true");
  await expect(fileBtn).toHaveText("Mark File Unreviewed");
  await expect(fileBtn).toHaveAttribute("aria-pressed", "true");

  await page.locator('.review-file-link[data-file-path="src/service.rs"]').click();
  await expect(page.locator("#review-file-title")).toHaveText("src/service.rs");
  await page.locator('.review-file-link[data-file-path="docs/requirements/auth.md"]').click();
  await expect(fileBtn).toHaveText("Mark File Unreviewed");
  await expect(fileBtn).toHaveAttribute("aria-pressed", "true");

  await page.reload();
  await expect(fileBtn).toHaveText("Mark File Unreviewed");
  await expect(fileBtn).toHaveAttribute("aria-pressed", "true");
  await expect(overviewBtn).toHaveText("Mark Unreviewed");
  await expect(overviewBtn).toHaveAttribute("aria-pressed", "true");

  await overviewBtn.click();
  await expect(overview).toHaveAttribute("data-section-state", "unreviewed");
  await expect(overviewBtn).toHaveText("Mark Reviewed");
  await expect(overviewBtn).toHaveAttribute("aria-pressed", "false");
  await expect(rules).toHaveAttribute("data-section-state", "reviewed");
  await expect(fileBtn).toHaveText("Mark File Reviewed");
  await expect(fileBtn).toHaveAttribute("aria-pressed", "false");

  await page.reload();
  await expect(overview).toHaveAttribute("data-section-state", "unreviewed");
  await expect(rules).toHaveAttribute("data-section-state", "reviewed");
  await expect(fileBtn).toHaveText("Mark File Reviewed");
  await expect(fileBtn).toHaveAttribute("aria-pressed", "false");

  await fileBtn.click();
  await expect(fileBtn).toHaveText("Mark File Unreviewed");
  await expect(fileBtn).toHaveAttribute("aria-pressed", "true");

  await fileBtn.click();
  await expect(overview).toHaveAttribute("data-section-state", "unreviewed");
  await expect(rules).toHaveAttribute("data-section-state", "unreviewed");
  await expect(overviewBtn).toHaveText("Mark Reviewed");
  await expect(overviewBtn).toHaveAttribute("aria-pressed", "false");
  await expect(rulesBtn).toHaveText("Mark Reviewed");
  await expect(rulesBtn).toHaveAttribute("aria-pressed", "false");
  await expect(fileBtn).toHaveText("Mark File Reviewed");
  await expect(fileBtn).toHaveAttribute("aria-pressed", "false");

  await page.reload();
  await expect(overview).toHaveAttribute("data-section-state", "unreviewed");
  await expect(rules).toHaveAttribute("data-section-state", "unreviewed");
  await expect(fileBtn).toHaveText("Mark File Reviewed");
  await expect(fileBtn).toHaveAttribute("aria-pressed", "false");
});

test("updated_section_unmark_apply_file_sync_and_branch_frozen_then_preserve_toggle_states", async ({
  page,
  reviewFixture,
}) => {
  await page.goto(reviewFixture.session.url);
  const parsedUrl = new URL(reviewFixture.session.url);
  const token = parsedUrl.searchParams.get("token");

  await page.locator('.review-file-link[data-file-path="docs/requirements/auth.md"]').click();
  const fileBtn = page.locator("[data-mark-file-reviewed]");
  const overview = page.locator('section.review-section[data-section-key*="Overview"]');
  const rules = page.locator('section.review-section[data-section-key*="Rules"]');
  const overviewBtn = overview.locator("[data-mark-section]");
  const rulesBtn = rules.locator("[data-mark-section]");

  await fileBtn.click();
  await expect(fileBtn).toHaveText("Mark File Unreviewed");
  await expect(fileBtn).toHaveAttribute("aria-pressed", "true");

  await writeFile(
    join(reviewFixture.repoDir, "docs/requirements/auth.md"),
    [
      "# Overview",
      "",
      "Updated overview for unmark verification.",
      "",
      "See [Glossary](../glossary.md).",
      "",
      "# Rules",
      "",
      "```plantuml",
      "@startuml",
      "Alice -> Bob: rule check",
      "@enduml",
      "```",
      "",
    ].join("\n"),
  );
  await runGit(reviewFixture.repoDir, ["add", "docs/requirements/auth.md"]);
  await runGit(reviewFixture.repoDir, ["commit", "-m", "edit overview"]);

  const updateBanner = page.locator('.review-banner[data-banner-kind="update"]');
  await expect(updateBanner).toBeVisible();
  await updateBanner.getByRole("button", { name: "Apply & Stay Here" }).click();

  await expect(overview).toHaveAttribute("data-section-state", "updated");
  await expect(overviewBtn).toHaveText("Mark Reviewed");
  await expect(overviewBtn).toHaveAttribute("aria-pressed", "false");
  await expect(rules).toHaveAttribute("data-section-state", "reviewed");
  await expect(rulesBtn).toHaveText("Mark Unreviewed");
  await expect(rulesBtn).toHaveAttribute("aria-pressed", "true");
  await expect(fileBtn).toHaveText("Mark File Reviewed");
  await expect(fileBtn).toHaveAttribute("aria-pressed", "false");

  const snapshotId = Number.parseInt(
    await page.locator(".review-shell").getAttribute("data-snapshot-id"),
    10,
  );
  const unmarkResponse = await page.request.post(
    new URL("/review/sections/reviewed", parsedUrl.origin).toString(),
    {
      headers: {
        "Content-Type": "application/json",
        "X-Lens-Token": token,
      },
      data: {
        path: "docs/requirements/auth.md",
        scope: { kind: "section", heading_path: ["Overview"], occurrence: 0 },
        snapshot_id: snapshotId,
        reviewed: false,
      },
    },
  );
  expect(unmarkResponse.status()).toBe(200);
  await expect(overview).toHaveAttribute("data-section-state", "unreviewed");
  await expect(overviewBtn).toHaveText("Mark Reviewed");
  await expect(overviewBtn).toHaveAttribute("aria-pressed", "false");
  await expect(rules).toHaveAttribute("data-section-state", "reviewed");
  await expect(rulesBtn).toHaveText("Mark Unreviewed");
  await expect(rulesBtn).toHaveAttribute("aria-pressed", "true");

  await runGit(reviewFixture.repoDir, ["checkout", "-b", "frozen-toggle-check"]);
  await expect(page.locator('.review-banner[data-banner-kind="branch"]')).toBeVisible();
  await expect(overviewBtn).toHaveText("Mark Reviewed");
  await expect(overviewBtn).toHaveAttribute("aria-pressed", "false");
  await expect(overviewBtn).toBeDisabled();
  await expect(rulesBtn).toHaveText("Mark Unreviewed");
  await expect(rulesBtn).toHaveAttribute("aria-pressed", "true");
  await expect(rulesBtn).toBeDisabled();
  await expect(fileBtn).toHaveText("Mark File Reviewed");
  await expect(fileBtn).toHaveAttribute("aria-pressed", "false");
  await expect(fileBtn).toBeDisabled();
});

test("zero_section_markdown_and_all_reviewed_branch_freeze_then_render_disabled_file_toggle", async ({
  page,
  reviewFixture,
}) => {
  await writeFile(join(reviewFixture.repoDir, "docs/empty.md"), "");
  await runGit(reviewFixture.repoDir, ["add", "docs/empty.md"]);
  await runGit(reviewFixture.repoDir, ["commit", "-m", "add empty markdown"]);

  const parsedUrl = new URL(reviewFixture.session.url);
  const token = parsedUrl.searchParams.get("token");
  await expect
    .poll(async () => {
      const response = await page.request.get(
        `${parsedUrl.origin}/review/files?token=${encodeURIComponent(token)}`,
      );
      if (!response.ok()) return false;
      const body = await response.json();
      return body.specs_and_docs.some((entry) => entry.path === "docs/empty.md");
    })
    .toBe(true);
  await page.goto(
    `${parsedUrl.origin}/review/view/docs/empty.md?token=${encodeURIComponent(token)}`,
  );
  const emptyFileBtn = page.locator("[data-mark-file-reviewed]");
  await expect(emptyFileBtn).toHaveText("Mark File Reviewed");
  await expect(emptyFileBtn).toHaveAttribute("aria-pressed", "false");
  await expect(emptyFileBtn).toBeDisabled();

  await page.locator('.review-file-link[data-file-path="docs/requirements/auth.md"]').click();
  const fileBtn = page.locator("[data-mark-file-reviewed]");
  await fileBtn.click();
  await expect(fileBtn).toHaveText("Mark File Unreviewed");
  await expect(fileBtn).toHaveAttribute("aria-pressed", "true");
  await expect(fileBtn).toBeEnabled();

  await runGit(reviewFixture.repoDir, ["checkout", "-b", "frozen-all-reviewed"]);
  await expect(page.locator('.review-banner[data-banner-kind="branch"]')).toBeVisible();
  await expect(fileBtn).toHaveText("Mark File Unreviewed");
  await expect(fileBtn).toHaveAttribute("aria-pressed", "true");
  await expect(fileBtn).toBeDisabled();
});

test("stale_mark_reviewed_response_after_navigation_then_does_not_overwrite_active_file_controls", async ({
  page,
  reviewFixture,
}) => {
  await page.goto(reviewFixture.session.url);
  const authLink = page.locator('.review-file-link[data-file-path="docs/requirements/auth.md"]');
  const readmeLink = page.locator('.review-file-link[data-file-path="README.md"]');
  const fileBtn = page.locator("[data-mark-file-reviewed]");

  await authLink.click();
  await expect(page.locator("#review-file-title")).toHaveText("docs/requirements/auth.md");

  let releaseResponse;
  const responseGate = new Promise((resolve) => {
    releaseResponse = resolve;
  });
  let markRequestSeen;
  const requestStarted = new Promise((resolve) => {
    markRequestSeen = resolve;
  });

  await page.route("**/review/sections/reviewed", async (route) => {
    markRequestSeen();
    await responseGate;
    const response = await route.fetch();
    await route.fulfill({ response });
  });

  const responseProcessed = page.waitForResponse((response) =>
    response.url().includes("/review/sections/reviewed") && response.status() === 200,
  );
  await fileBtn.click();
  await requestStarted;

  await readmeLink.click();
  await expect(page.locator("#review-file-title")).toHaveText("README.md");
  const readmeSection = page.locator("section.review-section").first();
  const readmeSectionBtn = readmeSection.locator("[data-mark-section]");
  await expect(readmeSection).toHaveAttribute("data-section-state", "unreviewed");
  await expect(fileBtn).toHaveText("Mark File Reviewed");
  await expect(fileBtn).toHaveAttribute("aria-pressed", "false");
  await expect(fileBtn).toBeEnabled();

  releaseResponse();
  await responseProcessed;
  await expect(authLink).toContainText("2/2 rev");

  await expect(page.locator("#review-file-title")).toHaveText("README.md");
  await expect(readmeSection).toHaveAttribute("data-section-state", "unreviewed");
  await expect(readmeSectionBtn).toHaveText("Mark Reviewed");
  await expect(readmeSectionBtn).toHaveAttribute("aria-pressed", "false");
  await expect(readmeSectionBtn).toBeEnabled();
  await expect(fileBtn).toHaveText("Mark File Reviewed");
  await expect(fileBtn).toHaveAttribute("aria-pressed", "false");
  await expect(fileBtn).toBeEnabled();

  await page.unroute("**/review/sections/reviewed");
});

async function startReviewFixture() {
  const rootDir = await mkdtemp(join(tmpdir(), "lens-review-browser-"));
  const repoDir = join(rootDir, "repo");
  const binDir = join(rootDir, "bin");
  const runtimeDir = join(rootDir, "runtime");
  const stateDir = join(rootDir, "state");
  const homeDir = join(rootDir, "home");
  await Promise.all([
    mkdir(join(repoDir, "docs/requirements"), { recursive: true }),
    mkdir(join(repoDir, "docs/architecture"), { recursive: true }),
    mkdir(join(repoDir, "src"), { recursive: true }),
    mkdir(binDir, { recursive: true }),
    mkdir(runtimeDir, { recursive: true }),
    mkdir(homeDir, { recursive: true }),
  ]);
  await chmod(runtimeDir, 0o700);
  await writeFile(join(binDir, "xdg-open"), "#!/bin/sh\nexit 0\n");
  await chmod(join(binDir, "xdg-open"), 0o755);

  await writeFile(join(repoDir, "docs/glossary.md"), "# Glossary\n\nShared term definition.\n");
  await writeFile(join(repoDir, "README.md"), "# Fixture\n\nBase readme.\n");
  await runGit(repoDir, ["init", "-b", "main"]);
  await runGit(repoDir, ["config", "user.name", "Lens Test"]);
  await runGit(repoDir, ["config", "user.email", "lens-test@example.com"]);
  await runGit(repoDir, ["config", "commit.gpgsign", "false"]);
  await runGit(repoDir, ["add", "-A"]);
  await runGit(repoDir, ["commit", "-m", "base commit"]);

  await runGit(repoDir, ["checkout", "-b", "feat"]);
  await writeFile(
    join(repoDir, "docs/requirements/auth.md"),
    [
      "# Overview",
      "",
      "Initial overview text.",
      "",
      "See [Glossary](../glossary.md).",
      "",
      "# Rules",
      "",
      "```plantuml",
      "@startuml",
      "Alice -> Bob: rule check",
      "@enduml",
      "```",
      "",
    ].join("\n"),
  );
  await writeFile(
    join(repoDir, "docs/architecture/diagram.puml"),
    "@startuml\nAlice -> Bob: review\n@enduml\n",
  );
  await writeFile(join(repoDir, "README.md"), "# Fixture\n\nUpdated readme.\n");
  await writeFile(
    join(repoDir, "src/service.rs"),
    "pub fn start() {}\npub fn handle() {}\npub fn stop() {}\n",
  );
  await runGit(repoDir, ["add", "-A"]);
  await runGit(repoDir, ["commit", "-m", "feature changes"]);

  const renderer = await startRenderer();
  const lensBinary = process.env.LENS_BROWSER_TEST_BINARY;
  if (!lensBinary) {
    throw new Error("Playwright global setup did not provide the Lens executable path");
  }
  const env = {
    ...process.env,
    HOME: homeDir,
    LENS_STATE_DIR: stateDir,
    LENS_PLANTUML_SERVER: renderer.url,
    PATH: `${binDir}:${process.env.PATH}`,
    XDG_RUNTIME_DIR: runtimeDir,
  };

  const openReview = async () => {
    for (let attempt = 0; attempt < 20; attempt += 1) {
      const result = await runCommand(lensBinary, ["review", repoDir, "--base", "main"], { env });
      if (result.status === 0) {
        return result.stdout.trim();
      }
      if (result.stderr.includes("Lens background service is stopping") && attempt < 19) {
        await new Promise((resolve) => setTimeout(resolve, 100));
        continue;
      }
      throw new Error(`lens review failed (${result.status}): ${result.stderr}`);
    }
  };

  const exportComments = async (flags) =>
    runCommand(lensBinary, ["review", "export", repoDir, ...flags], { env });

  const stopService = async () => {
    await runCommand(lensBinary, ["stop"], { env });
  };

  const url = await openReview();
  return {
    repoDir,
    stateDir,
    session: { url },
    openReview,
    exportComments,
    stopService,
    stop: async () => {
      try {
        await stopService();
      } finally {
        await renderer.stop();
        await rm(rootDir, { recursive: true, force: true });
      }
    },
  };
}

async function startRenderer() {
  const server = createServer((_request, response) => {
    response.writeHead(200, { "content-type": "image/svg+xml" });
    response.end('<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"></svg>');
  });
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  const address = server.address();
  return {
    url: `http://127.0.0.1:${address.port}`,
    stop: () =>
      new Promise((resolve, reject) =>
        server.close((error) => (error ? reject(error) : resolve())),
      ),
  };
}

async function runGit(cwd, args) {
  const result = await runCommand("git", ["-C", cwd, ...args], {});
  if (result.status !== 0) {
    throw new Error(`git ${args.join(" ")} failed (${result.status}): ${result.stderr}`);
  }
  return result.stdout;
}

function runCommand(command, args, options) {
  const child = spawn(command, args, {
    ...options,
    stdio: ["ignore", "pipe", "pipe"],
  });
  return new Promise((resolve, reject) => {
    let stdout = "";
    let stderr = "";
    const timeout = setTimeout(() => {
      child.kill();
      reject(new Error(`Command timed out: ${command} ${args.join(" ")}`));
    }, 15_000);
    child.stdout.setEncoding("utf8");
    child.stderr.setEncoding("utf8");
    child.stdout.on("data", (chunk) => {
      stdout += chunk;
    });
    child.stderr.on("data", (chunk) => {
      stderr += chunk;
    });
    child.once("error", (error) => {
      clearTimeout(timeout);
      reject(error);
    });
    child.once("close", (status) => {
      clearTimeout(timeout);
      resolve({ status, stdout, stderr });
    });
  });
}
