import { spawn } from "node:child_process";
import { once } from "node:events";
import { chmod, mkdir, mkdtemp, rm, unlink, writeFile } from "node:fs/promises";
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

async function startReviewFixture() {
  const rootDir = await mkdtemp(join(tmpdir(), "lens-review-resolve-"));
  const repoDir = join(rootDir, "repo");
  const binDir = join(rootDir, "bin");
  const runtimeDir = join(rootDir, "runtime");
  const stateDir = join(rootDir, "state");
  const homeDir = join(rootDir, "home");
  await Promise.all([
    mkdir(join(repoDir, "docs/requirements"), { recursive: true }),
    mkdir(join(repoDir, "src"), { recursive: true }),
    mkdir(binDir, { recursive: true }),
    mkdir(runtimeDir, { recursive: true }),
    mkdir(homeDir, { recursive: true }),
  ]);
  await chmod(runtimeDir, 0o700);
  await writeFile(join(binDir, "xdg-open"), "#!/bin/sh\nexit 0\n");
  await chmod(join(binDir, "xdg-open"), 0o755);

  await writeFile(join(repoDir, "README.md"), "# Fixture\n\nBase readme.\n");
  await writeFile(join(repoDir, "src/service.rs"), "pub fn start() {}\n");
  await runGit(repoDir, ["init", "-b", "main"]);
  await runGit(repoDir, ["config", "user.name", "Lens Test"]);
  await runGit(repoDir, ["config", "user.email", "lens-test@example.com"]);
  await runGit(repoDir, ["config", "commit.gpgsign", "false"]);
  await runGit(repoDir, ["add", "-A"]);
  await runGit(repoDir, ["commit", "-m", "base commit"]);

  await runGit(repoDir, ["checkout", "-b", "feat"]);
  await writeFile(
    join(repoDir, "docs/requirements/auth.md"),
    ["# Overview", "", "Initial overview.", "", "# Rules", "", "Rule details.", ""].join("\n"),
  );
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

  const stopService = async () => {
    await runCommand(lensBinary, ["stop"], { env });
  };

  const url = await openReview();
  return {
    repoDir,
    session: { url },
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
