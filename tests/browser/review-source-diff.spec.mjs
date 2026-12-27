import { chmod, rm, symlink, writeFile } from "node:fs/promises";
import { join } from "node:path";

import { expect, test } from "@playwright/test";

import { runGit, startReviewFixture } from "./review-fixture.mjs";

function numberedLines(prefix, count) {
  return Array.from({ length: count }, (_, idx) => `${prefix} ${idx + 1}`).join("\n") + "\n";
}

function replaceLine(text, lineNumber, nextLine) {
  const lines = text.split("\n");
  lines[lineNumber - 1] = nextLine;
  return lines.join("\n");
}

async function assertUniqueLineIds(page) {
  const duplicateCount = await page.evaluate(() => {
    const seen = new Set();
    let duplicates = 0;
    for (const el of document.querySelectorAll('.source-table tr[id^="L"]')) {
      if (seen.has(el.id)) duplicates += 1;
      seen.add(el.id);
    }
    return duplicates;
  });
  expect(duplicateCount).toBe(0);
}

test("modified_code_then_opens_single_column_diff_by_default_and_toggles_full_file", async ({
  page,
}) => {
  const baseCode = numberedLines("const value =", 40);
  const featureCode = replaceLine(
    replaceLine(baseCode, 12, "const value = 120;"),
    13,
    "const value = 130;",
  );

  const fixture = await startReviewFixture({
    tempPrefix: "lens-review-source-diff-default-",
    baseFiles: { "src/service.rs": baseCode },
    featureFiles: { "src/service.rs": featureCode },
  });
  try {
    await page.goto(fixture.session.url);
    await page.locator('.review-file-link[data-file-path="src/service.rs"]').click();

    const diffBtn = page.locator('[data-source-view-toggle="diff"]');
    const fullBtn = page.locator('[data-source-view-toggle="full"]');
    await expect(diffBtn).toHaveAttribute("aria-pressed", "true");
    await expect(fullBtn).toHaveAttribute("aria-pressed", "false");

    const diffTable = page.locator("table.review-source-diff-table");
    await expect(diffTable).toBeVisible();
    await expect(diffTable.locator("tr.review-diff-hunk-row")).toHaveCount(1);
    await expect(diffTable.locator("td.review-diff-hunk-header")).toContainText(
      "@@ -9,8 +9,8 @@",
    );
    expect(await diffTable.locator("tr.review-diff-line").first().locator("td").count()).toBe(3);
    await expect(diffTable.locator("tr.review-diff-line-context")).toHaveCount(6);
    await expect(diffTable.locator("tr.review-diff-line-removed")).toHaveCount(2);
    await expect(diffTable.locator("tr.review-diff-line-added")).toHaveCount(2);
    await assertUniqueLineIds(page);

    await fullBtn.click();
    await expect(fullBtn).toHaveAttribute("aria-pressed", "true");
    await expect(diffBtn).toHaveAttribute("aria-pressed", "false");

    const fullTable = page.locator('table.source-table[data-source-view-mode="full"]');
    await expect(fullTable).toBeVisible();
    await expect(fullTable.locator('tbody tr.source-line[id^="L"]')).toHaveCount(40);
    await expect(fullTable.locator('tr[data-line-changed="1"]')).toHaveCount(2);
    await expect(fullTable.locator("tr#L12")).toHaveAttribute("data-line-changed", "1");
    await expect(fullTable.locator("tr#L13")).toHaveAttribute("data-line-changed", "1");
    await assertUniqueLineIds(page);

    await diffBtn.click();
    await expect(diffTable).toBeVisible();
    await assertUniqueLineIds(page);
  } finally {
    await fixture.stop();
  }
});

test("diff_mode_comments_then_anchor_working_tree_lines_ignore_removed_rows_and_survive_toggle", async ({
  page,
}) => {
  const baseCode = numberedLines("fn line_", 30);
  const featureCode = replaceLine(baseCode, 10, "fn line_ten_updated() {}");

  const fixture = await startReviewFixture({
    tempPrefix: "lens-review-source-diff-comments-",
    baseFiles: { "src/service.rs": baseCode },
    featureFiles: { "src/service.rs": featureCode },
  });
  try {
    await page.goto(fixture.session.url);
    await page.locator('.review-file-link[data-file-path="src/service.rs"]').click();

    const removedRow = page.locator("tr.review-diff-line-removed").first();
    await expect(removedRow).toBeVisible();
    expect(await removedRow.getAttribute("id")).toBeNull();
    expect(await removedRow.getAttribute("data-commentable-line")).toBeNull();
    await expect(removedRow.locator("a")).toHaveCount(0);

    await page.locator('tr#L10 td.review-diff-new-num.line-num a').click();
    const addedEditor = page.locator('textarea[data-draft-key="new:lines:src/service.rs:10-10"]');
    await expect(addedEditor).toBeVisible();
    await expect(page.locator("tr.review-line-comments-row td").first()).toHaveAttribute(
      "colspan",
      "3",
    );
    await addedEditor.fill("Check updated line 10.");
    await addedEditor.locator("xpath=ancestor::form").getByRole("button", { name: "Save Draft" }).click();

    const savedCard = page.locator(".review-comment-card", { hasText: "Check updated line 10." });
    await expect(savedCard).toBeVisible();
    await savedCard.getByRole("button", { name: "Publish for Agent" }).click();
    await expect(
      page.locator(".review-comment-card", { hasText: "Check updated line 10." }).locator(".review-comment-state"),
    ).toHaveText("published");

    await page.locator('tr#L9 td.review-diff-new-num.line-num a').click();
    const contextDraft = page.locator('textarea[data-draft-key="new:lines:src/service.rs:9-9"]');
    await contextDraft.fill("Unsaved context draft");

    await page.locator('[data-source-view-toggle="full"]').click();
    await expect(
      page.locator(".review-comment-card", { hasText: "Check updated line 10." }),
    ).toBeVisible();
    await expect(page.locator("tr.review-line-comments-row td").first()).toHaveAttribute(
      "colspan",
      "2",
    );
    await expect(
      page.locator('textarea[data-draft-key="new:lines:src/service.rs:9-9"]'),
    ).toHaveValue("Unsaved context draft");

    await page.locator('[data-source-view-toggle="diff"]').click();
    await expect(
      page.locator(".review-comment-card", { hasText: "Check updated line 10." }),
    ).toBeVisible();
    await expect(page.locator("tr.review-line-comments-row td").first()).toHaveAttribute(
      "colspan",
      "3",
    );
    await expect(
      page.locator('textarea[data-draft-key="new:lines:src/service.rs:9-9"]'),
    ).toHaveValue("Unsaved context draft");
  } finally {
    await fixture.stop();
  }
});

test("deep_link_outside_diff_hunks_then_switches_to_full_file_and_clears_sticky_header", async ({
  page,
}) => {
  const baseCode = numberedLines("let row =", 140);
  const featureCode = replaceLine(baseCode, 12, "let row = 12_000;");

  const fixture = await startReviewFixture({
    tempPrefix: "lens-review-source-diff-deeplink-",
    baseFiles: { "src/service.rs": baseCode },
    featureFiles: { "src/service.rs": featureCode },
  });
  try {
    const token = new URL(fixture.session.url).searchParams.get("token");
    const origin = new URL(fixture.session.url).origin;

    await page.goto(`${origin}/review/view/src/service.rs?token=${encodeURIComponent(token)}#L120`);
    await expect(page.locator('[data-source-view-toggle="full"]')).toHaveAttribute(
      "aria-pressed",
      "true",
    );
    await expect(page.locator("tr#L120")).toHaveClass(/source-line-targeted/);

    const metrics = await page.evaluate(() => {
      const sticky = document.querySelector("#review-sticky-top");
      const target = document.querySelector("tr#L120");
      return {
        stickyBottom: sticky.getBoundingClientRect().bottom,
        targetTop: target.getBoundingClientRect().top,
      };
    });
    expect(metrics.targetTop).toBeGreaterThanOrEqual(metrics.stickyBottom - 1);

    await page.locator('[data-source-view-toggle="diff"]').click();
    await expect(page.locator("table.review-source-diff-table")).toBeVisible();

    await page.evaluate(() => {
      window.location.hash = "#L118-L122";
    });
    await expect(page.locator('[data-source-view-toggle="full"]')).toHaveAttribute(
      "aria-pressed",
      "true",
    );
    for (const line of [118, 119, 120, 121, 122]) {
      await expect(page.locator(`tr#L${line}`)).toHaveClass(/source-line-targeted/);
    }
  } finally {
    await fixture.stop();
  }
});

test("modified_puml_and_json_spec_then_render_single_column_source_diff_and_sync_tabs", async ({
  page,
}) => {
  const pumlLines = ["@startuml"];
  for (let i = 1; i <= 25; i += 1) {
    pumlLines.push(`Alice -> Bob : msg ${i}`);
  }
  pumlLines.push("@enduml");
  const basePuml = pumlLines.join("\n") + "\n";
  const featurePuml = replaceLine(basePuml, 3, "Alice -> Bob : msg 2 updated");

  const baseJson = '{\n  "version": 1,\n  "enabled": false\n}\n';
  const featureJson = '{\n  "version": 2,\n  "enabled": false\n}\n';

  const fixture = await startReviewFixture({
    tempPrefix: "lens-review-source-diff-puml-json-",
    baseFiles: {
      "docs/architecture/flow.puml": basePuml,
      "docs/schema.json": baseJson,
    },
    featureFiles: {
      "docs/architecture/flow.puml": featurePuml,
      "docs/schema.json": featureJson,
    },
  });
  try {
    await page.goto(fixture.session.url);
    await page.locator('.review-file-link[data-file-path="docs/architecture/flow.puml"]').click();

    await expect(page.getByRole("tab", { name: "Diagram" })).toHaveAttribute(
      "aria-selected",
      "true",
    );
    const controls = page.locator("[data-source-view-controls]");
    await expect(controls).toBeHidden();

    await page.getByRole("tab", { name: "Source" }).click();
    await expect(controls).toBeVisible();
    await expect(page.locator('[data-source-view-toggle="diff"]')).toHaveAttribute(
      "aria-pressed",
      "true",
    );
    await expect(page.locator("table.review-source-diff-table")).toBeVisible();

    const token = new URL(fixture.session.url).searchParams.get("token");
    const origin = new URL(fixture.session.url).origin;
    await page.goto(
      `${origin}/review/view/docs/architecture/flow.puml?token=${encodeURIComponent(token)}#L20`,
    );
    await expect(page.getByRole("tab", { name: "Source" })).toHaveAttribute(
      "aria-selected",
      "true",
    );
    await expect(controls).toBeVisible();
    await expect(page.locator('[data-source-view-toggle="full"]')).toHaveAttribute(
      "aria-pressed",
      "true",
    );
    await expect(page.locator("tr#L20")).toHaveClass(/source-line-targeted/);

    await page.locator('.review-file-link[data-file-path="docs/schema.json"]').click();
    await expect(page.locator('[data-source-view-toggle="diff"]')).toHaveAttribute(
      "aria-pressed",
      "true",
    );
    await expect(page.locator("table.review-source-diff-table")).toBeVisible();
    await page.locator('[data-source-view-toggle="full"]').click();
    await expect(page.locator('tr#L2[data-line-changed="1"]')).toBeVisible();
  } finally {
    await fixture.stop();
  }
});

test("added_unchanged_renamed_and_mode_only_sources_then_match_toggle_rules", async ({ page }) => {
  const fixture = await startReviewFixture({
    tempPrefix: "lens-review-source-diff-states-",
    baseFiles: {
      "docs/guide.md": "# Guide\n\n[Linked](../src/linked.rs#L1)\n",
      "src/linked.rs": "pub fn stable() -> bool { true }\n",
      "src/before_move.rs": "pub fn moved() -> usize { 1 }\n",
      "src/script.sh": "#!/bin/sh\necho ok\n",
    },
    featureFiles: {
      "docs/guide.md": "# Guide\n\nUpdated.\n\n[Linked](../src/linked.rs#L1)\n",
      "src/added.rs": "pub fn one() {}\npub fn two() {}\npub fn three() {}\n",
    },
  });
  try {
    await runGit(fixture.repoDir, ["mv", "src/before_move.rs", "src/after_move.rs"]);
    await chmod(join(fixture.repoDir, "src/script.sh"), 0o755);
    await runGit(fixture.repoDir, ["add", "-A"]);
    await runGit(fixture.repoDir, ["commit", "-m", "rename and mode change"]);
    await fixture.stopService();
    const reopenedUrl = await fixture.openReview();

    await page.goto(reopenedUrl);

    await page.locator('.review-file-link[data-file-path="src/added.rs"]').click();
    await expect(page.locator("[data-source-view-controls]")).toBeVisible();
    await page.locator('[data-source-view-toggle="diff"]').click();
    await expect(page.locator("tr.review-diff-line-added")).toHaveCount(3);

    await page.locator('.review-file-link[data-file-path="src/after_move.rs"]').click();
    await expect(page.locator("[data-source-view-controls]")).toHaveCount(0);
    await expect(page.locator('table.source-table[data-source-view-mode="full"]')).toBeVisible();

    await page.locator('.review-file-link[data-file-path="src/script.sh"]').click();
    await expect(page.locator("[data-source-view-controls]")).toHaveCount(0);
    await expect(page.locator('table.source-table[data-source-view-mode="full"]')).toBeVisible();

    await page.locator('.review-file-link[data-file-path="docs/guide.md"]').click();
    await page.locator('a[href*="/review/view/src/linked.rs"]').click();
    await expect(page.locator("[data-source-view-controls]")).toHaveCount(0);
    await expect(page.locator("tr#L1")).toBeVisible();
  } finally {
    await fixture.stop();
  }
});

test("unavailable_base_working_tree_notices_and_mobile_viewport_then_stay_single_column_without_overflow", async ({
  page,
}) => {
  const longToken = "a".repeat(160);
  const fixture = await startReviewFixture({
    tempPrefix: "lens-review-source-diff-fallback-",
    baseFiles: {
      "src/wide.rs": `pub const ITEM: &str = "short";\n`,
      "src/binary_base.rs": Buffer.from([0x00, 0x01, 0x02, 0x03]),
      "src/oversized.txt": "small\n",
      "src/binary_wt.txt": "text\n",
    },
    featureFiles: {
      "src/wide.rs": `pub const ITEM: &str = "${longToken}";\n`,
      "src/binary_base.rs": "pub fn recovered() -> bool { true }\n",
      "src/oversized.txt": Buffer.alloc(2_097_153, "x"),
      "src/binary_wt.txt": Buffer.from([0x00, 0x41, 0x42]),
    },
  });
  try {
    await page.goto(fixture.session.url);
    await page.locator('.review-file-link[data-file-path="src/binary_base.rs"]').click();
    await expect(page.locator("[data-base-diff-unavailable]")).toContainText(
      "Base diff unavailable",
    );
    await expect(page.locator("[data-source-view-controls]")).toHaveCount(0);
    await expect(page.locator("tr#L1")).toBeVisible();

    await page.locator('.review-file-link[data-file-path="src/oversized.txt"]').click();
    await expect(page.locator('[data-notice-kind="oversized"]')).toBeVisible();
    await expect(page.locator("[data-source-view-controls]")).toHaveCount(0);

    await page.locator('.review-file-link[data-file-path="src/binary_wt.txt"]').click();
    await expect(page.locator('[data-notice-kind="binary"]')).toBeVisible();
    await expect(page.locator("[data-source-view-controls]")).toHaveCount(0);

    await page.setViewportSize({ width: 390, height: 844 });
    await page.locator("[data-mobile-drawer-toggle]").click();
    await page.locator('.review-file-link[data-file-path="src/wide.rs"]').click();
    await expect(page.locator("table.review-source-diff-table")).toBeVisible();
    const layout = await page.evaluate(() => ({
      scrollWidth: document.documentElement.scrollWidth,
      innerWidth: window.innerWidth,
    }));
    expect(layout.scrollWidth).toBeLessThanOrEqual(layout.innerWidth);
  } finally {
    await fixture.stop();
  }

  const symlinkFixture = await startReviewFixture({
    tempPrefix: "lens-review-source-diff-symlink-",
    baseFiles: { "src/target.rs": "pub fn t() {}\n" },
    featureFiles: { "src/other.rs": "pub fn o() {}\n" },
  });
  try {
    await runGit(symlinkFixture.repoDir, ["checkout", "main"]);
    await symlink("target.rs", join(symlinkFixture.repoDir, "src/replaced.rs"));
    await runGit(symlinkFixture.repoDir, ["add", "src/replaced.rs"]);
    await runGit(symlinkFixture.repoDir, ["commit", "-m", "base symlink"]);
    await runGit(symlinkFixture.repoDir, ["checkout", "feat"]);
    await runGit(symlinkFixture.repoDir, ["rebase", "main"]);
    await rm(join(symlinkFixture.repoDir, "src/replaced.rs"), { force: true });
    await writeFile(join(symlinkFixture.repoDir, "src/replaced.rs"), "pub fn regular() {}\n");
    await runGit(symlinkFixture.repoDir, ["add", "src/replaced.rs"]);
    await runGit(symlinkFixture.repoDir, ["commit", "-m", "replace symlink with file"]);
    await symlinkFixture.stopService();
    const altUrl = await symlinkFixture.openReview();

    await page.setViewportSize({ width: 1440, height: 900 });
    await page.goto(altUrl);
    await page.locator('.review-file-link[data-file-path="src/replaced.rs"]').click();
    await expect(page.locator("[data-base-diff-unavailable]")).toContainText(
      "Base diff unavailable",
    );
    await expect(page.locator("[data-source-view-controls]")).toHaveCount(0);
    await expect(page.locator("tr#L1")).toBeVisible();
  } finally {
    await symlinkFixture.stop();
  }
});

test("full_file_mode_with_unsaved_draft_outside_hunks_then_survives_apply_and_stay_here", async ({
  page,
}) => {
  const baseCode = numberedLines("let entry =", 40);
  const featureCode = replaceLine(baseCode, 10, "let entry = 100;");
  const updatedFeatureCode = replaceLine(featureCode, 11, "let entry = 110;");

  const fixture = await startReviewFixture({
    tempPrefix: "lens-review-source-diff-preserve-mode-",
    baseFiles: { "src/service.rs": baseCode },
    featureFiles: { "src/service.rs": featureCode },
  });
  try {
    await page.goto(fixture.session.url);
    await page.locator('.review-file-link[data-file-path="src/service.rs"]').click();

    await expect(page.locator('[data-source-view-toggle="diff"]')).toHaveAttribute(
      "aria-pressed",
      "true",
    );
    await page.locator('[data-source-view-toggle="full"]').click();
    await expect(page.locator('[data-source-view-toggle="full"]')).toHaveAttribute(
      "aria-pressed",
      "true",
    );
    expect(new URL(page.url()).hash).toBe("");

    await page.locator("tr#L35 td.line-num a").click();
    const draftEditor = page.locator('textarea[data-draft-key="new:lines:src/service.rs:35-35"]');
    await expect(draftEditor).toBeVisible();
    await draftEditor.fill("Keep this draft outside diff hunks.");

    await writeFile(join(fixture.repoDir, "src/service.rs"), updatedFeatureCode);
    await runGit(fixture.repoDir, ["add", "-A"]);
    await runGit(fixture.repoDir, ["commit", "-m", "update line 11"]);

    const applyBtn = page.getByRole("button", { name: "Apply & Stay Here" });
    await expect(applyBtn).toBeVisible();
    await applyBtn.click();

    await expect(page.locator('[data-source-view-toggle="full"]')).toHaveAttribute(
      "aria-pressed",
      "true",
    );
    await expect(page.locator('table.source-table[data-source-view-mode="full"]')).toBeVisible();
    await expect(page.locator("tr#L11")).toHaveAttribute("data-line-changed", "1");
    await expect(
      page.locator('textarea[data-draft-key="new:lines:src/service.rs:35-35"]'),
    ).toHaveValue("Keep this draft outside diff hunks.");
  } finally {
    await fixture.stop();
  }
});

test("toggling_source_view_after_hash_change_then_clears_stale_line_highlight", async ({
  page,
}) => {
  const baseCode = numberedLines("let row =", 40);
  const featureCode = replaceLine(baseCode, 10, "let row = 100;");

  const fixture = await startReviewFixture({
    tempPrefix: "lens-review-source-diff-stale-highlight-",
    baseFiles: { "src/service.rs": baseCode },
    featureFiles: { "src/service.rs": featureCode },
  });
  try {
    await page.goto(fixture.session.url);
    await page.locator('.review-file-link[data-file-path="src/service.rs"]').click();
    await expect(page.locator("table.review-source-diff-table")).toBeVisible();

    await page.evaluate(() => {
      window.location.hash = "#L10";
    });
    await expect(page.locator("table.review-source-diff-table tr#L10")).toHaveClass(
      /source-line-targeted/,
    );

    await page.locator('[data-source-view-toggle="full"]').click();
    await expect(page.locator('table.source-table[data-source-view-mode="full"]')).toBeVisible();
    await page.evaluate(() => {
      window.location.hash = "#L35";
    });
    await expect(
      page.locator('table.source-table[data-source-view-mode="full"] tr#L35'),
    ).toHaveClass(/source-line-targeted/);

    await page.locator('[data-source-view-toggle="diff"]').click();
    await expect(page.locator("table.review-source-diff-table")).toBeVisible();
    await expect(page.locator("table.review-source-diff-table tr.source-line-targeted")).toHaveCount(
      0,
    );

    await page.locator('[data-source-view-toggle="full"]').click();
    await expect(
      page.locator('table.source-table[data-source-view-mode="full"] tr.source-line-targeted'),
    ).toHaveCount(0);
  } finally {
    await fixture.stop();
  }
});
