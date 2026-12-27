#!/usr/bin/env node

import { spawn } from "node:child_process";
import { once } from "node:events";
import { existsSync } from "node:fs";
import { chmod, mkdir, mkdtemp, readFile, rm, stat, writeFile } from "node:fs/promises";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const DEFAULT_ARTIFACTS_DIR = "target/verification/artifacts";
const DEFAULT_BINARY_PATH = "target/debug/lens";
const VIEWPORT = { width: 1440, height: 900 };
const BANNER_TIMEOUT_MS = 10_000;
const COMMAND_TIMEOUT_MS = 30_000;
const REVIEW_RETRY_ATTEMPTS = 20;
const REVIEW_RETRY_DELAY_MS = 100;
const STOPPING_STDERR_MARKER = "Lens background service is stopping";

const INITIAL_AUTH_MARKDOWN = [
  "---",
  "title: Authentication Requirements",
  "status: accepted",
  "tags:",
  "  - security",
  "  - auth",
  "---",
  "",
  "# Overview",
  "",
  "Initial overview for the authentication service.",
  "",
  "See [Glossary](../glossary.md) and [Service implementation](../../src/service.rs).",
  "",
  "# Rules",
  "",
  "Inline formula: $E = mc^2$.",
  "",
  "$$",
  "\\sum_{i=1}^{n} x_i = S",
  "$$",
  "",
  "```mermaid",
  "flowchart LR",
  "  A[Client] --> B[Service]",
  "  B --> C[Store]",
  "```",
  "",
  "```plantuml",
  "@startuml",
  "Alice -> Bob: authenticate",
  "Bob --> Alice: token",
  "@enduml",
  "```",
  "",
].join("\n");

const UPDATED_RULES_AUTH_MARKDOWN = [
  "---",
  "title: Authentication Requirements",
  "status: accepted",
  "tags:",
  "  - security",
  "  - auth",
  "---",
  "",
  "# Overview",
  "",
  "Initial overview for the authentication service.",
  "",
  "See [Glossary](../glossary.md) and [Service implementation](../../src/service.rs).",
  "",
  "# Rules",
  "",
  "Updated rule: enforce short-lived rotating tokens.",
  "",
  "Inline formula: $E = mc^2$.",
  "",
  "$$",
  "\\sum_{i=1}^{n} x_i = S",
  "$$",
  "",
  "```mermaid",
  "flowchart LR",
  "  A[Client] --> B[Service]",
  "  B --> C[Store]",
  "```",
  "",
  "```plantuml",
  "@startuml",
  "Alice -> Bob: authenticate",
  "Bob --> Alice: token",
  "@enduml",
  "```",
  "",
].join("\n");

const FLOW_PUML = [
  "@startuml",
  "Client -> Service: request",
  "Service -> Store: verify",
  "@enduml",
  "",
].join("\n");

const INITIAL_SERVICE_RS = [
  "pub fn start() {}",
  "pub fn handle() {}",
  "pub fn stop() {}",
  "",
].join("\n");

const UPDATED_SERVICE_RS = [
  "pub fn start() {}",
  "pub fn handle_verified() {}",
  "pub fn stop() {}",
  "",
].join("\n");

const STUB_PLANTUML_SVG = [
  '<svg xmlns="http://www.w3.org/2000/svg" width="220" height="72" viewBox="0 0 220 72">',
  '<rect x="4" y="4" width="212" height="64" rx="8" fill="#f8fafc" stroke="#334155" stroke-width="1.5"/>',
  '<text x="110" y="40" text-anchor="middle" font-family="sans-serif" font-size="13" fill="#0f172a">Stub PlantUML Diagram</text>',
  "</svg>",
].join("");

const SUBCOMMANDS = new Map([
  ["doctor", runDoctor],
  ["prove-viewer", runProveViewer],
  ["prove-workbench", runProveWorkbench],
  ["prove-live-updates", runProveLiveUpdates],
  ["prove-comments", runProveComments],
  ["prove-all", runProveAll],
]);

function parseArgs(argv) {
  const args = argv.slice(2);
  let subcommand = "";
  let artifactsDir = DEFAULT_ARTIFACTS_DIR;
  let binaryPath = DEFAULT_BINARY_PATH;

  for (let i = 0; i < args.length; i += 1) {
    const token = args[i];
    if (token === "--artifacts-dir") {
      if (i + 1 >= args.length) {
        throw new Error("Missing value for --artifacts-dir");
      }
      artifactsDir = args[i + 1];
      i += 1;
    } else if (token.startsWith("--artifacts-dir=")) {
      artifactsDir = token.slice("--artifacts-dir=".length);
    } else if (token === "--binary") {
      if (i + 1 >= args.length) {
        throw new Error("Missing value for --binary");
      }
      binaryPath = args[i + 1];
      i += 1;
    } else if (token.startsWith("--binary=")) {
      binaryPath = token.slice("--binary=".length);
    } else if (token.startsWith("-")) {
      throw new Error(`Unknown flag: ${token}`);
    } else if (!subcommand) {
      subcommand = token;
    } else {
      throw new Error(`Unexpected argument: ${token}`);
    }
  }

  if (!subcommand || !SUBCOMMANDS.has(subcommand)) {
    const valid = Array.from(SUBCOMMANDS.keys()).join(", ");
    throw new Error(`Expected subcommand (${valid}), got: ${subcommand || "(none)"}`);
  }

  return {
    subcommand,
    artifactsDir: resolve(artifactsDir),
    binaryPath: resolve(binaryPath),
  };
}

function loadChromium() {
  const playwright = require("@playwright/test");
  return playwright.chromium;
}

function shellQuote(value) {
  return `'${value.replaceAll("'", "'\\''")}'`;
}

function assert(condition, message) {
  if (!condition) {
    throw new Error(message);
  }
}

function delay(ms) {
  return new Promise((resolvePromise) => {
    setTimeout(resolvePromise, ms);
  });
}

function runCommand(command, args, options = {}) {
  const timeoutMs = options.timeoutMs || COMMAND_TIMEOUT_MS;
  const child = spawn(command, args, {
    cwd: options.cwd,
    env: options.env,
    stdio: ["ignore", "pipe", "pipe"],
  });

  return new Promise((resolvePromise, reject) => {
    let stdout = "";
    let stderr = "";
    const timer = setTimeout(() => {
      child.kill();
      reject(new Error(`Command timed out after ${timeoutMs}ms: ${command} ${args.join(" ")}`));
    }, timeoutMs);

    child.stdout.setEncoding("utf8");
    child.stderr.setEncoding("utf8");
    child.stdout.on("data", (chunk) => {
      stdout += chunk;
    });
    child.stderr.on("data", (chunk) => {
      stderr += chunk;
    });
    child.once("error", (error) => {
      clearTimeout(timer);
      reject(error);
    });
    child.once("close", (exitCode, signal) => {
      clearTimeout(timer);
      resolvePromise({
        command,
        args,
        exitCode,
        signal,
        stdout,
        stderr,
      });
    });
  });
}

function recordCommand(receipt, result) {
  receipt.commands.push({
    command: result.command,
    args: result.args,
    exitCode: result.exitCode,
    stdout: result.stdout,
    stderr: result.stderr,
  });
  return result;
}

function recordHttpCheck(receipt, url, method, status, expected) {
  const ok = status === expected;
  receipt.httpChecks.push({ url, method, status, expected, ok });
  assert(ok, `HTTP ${method} ${url} returned ${status}, expected ${expected}`);
}

async function ensureBinary(binaryPath) {
  if (existsSync(binaryPath)) {
    return binaryPath;
  }
  const result = await runCommand("cargo", ["build", "--locked"], { timeoutMs: 180_000 });
  if (result.exitCode !== 0) {
    throw new Error(`cargo build --locked failed (${result.exitCode}): ${result.stderr}`);
  }
  assert(existsSync(binaryPath), `Lens binary not found after build: ${binaryPath}`);
  return binaryPath;
}

async function startStubPlantUmlServer() {
  let requestCount = 0;
  const server = createServer((_request, response) => {
    requestCount += 1;
    response.writeHead(200, { "content-type": "image/svg+xml; charset=utf-8" });
    response.end(STUB_PLANTUML_SVG);
  });
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  const address = server.address();
  return {
    url: `http://127.0.0.1:${address.port}`,
    getRequestCount: () => requestCount,
    close: () =>
      new Promise((resolvePromise, reject) => {
        server.close((error) => (error ? reject(error) : resolvePromise()));
      }),
  };
}

async function runGit(repoDir, args, receipt) {
  const result = await runCommand("git", ["-C", repoDir, ...args]);
  if (receipt) {
    recordCommand(receipt, result);
  }
  assert(
    result.exitCode === 0,
    `git ${args.join(" ")} failed (${result.exitCode}): ${result.stderr}`,
  );
  return result;
}

async function createSandbox(binaryPath) {
  const rootDir = await mkdtemp(join(tmpdir(), "lens-verify-"));
  const repoDir = join(rootDir, "repo");
  const binDir = join(rootDir, "bin");
  const homeDir = join(rootDir, "home");
  const runtimeDir = join(rootDir, "runtime");
  const stateDir = join(rootDir, "state");
  const openedUrlsPath = join(rootDir, "opened-urls.log");

  await Promise.all([
    mkdir(join(repoDir, "docs/requirements"), { recursive: true }),
    mkdir(join(repoDir, "docs/architecture"), { recursive: true }),
    mkdir(join(repoDir, "src"), { recursive: true }),
    mkdir(binDir, { recursive: true }),
    mkdir(homeDir, { recursive: true }),
    mkdir(runtimeDir, { recursive: true }),
    mkdir(stateDir, { recursive: true }),
  ]);
  await chmod(runtimeDir, 0o700);

  const xdgOpenPath = join(binDir, "xdg-open");
  await writeFile(
    xdgOpenPath,
    `#!/bin/sh\nprintf '%s\\n' "$1" >> ${shellQuote(openedUrlsPath)}\nexit 0\n`,
  );
  await chmod(xdgOpenPath, 0o755);

  await Promise.all([
    writeFile(join(repoDir, "docs/glossary.md"), "# Glossary\n\nShared authentication terms.\n"),
    writeFile(join(repoDir, "README.md"), "# Lens Verification Fixture\n\nBase readme.\n"),
  ]);

  await runGit(repoDir, ["init", "-b", "main"]);
  await runGit(repoDir, ["config", "user.name", "Lens Verify"]);
  await runGit(repoDir, ["config", "user.email", "lens-verify@example.com"]);
  await runGit(repoDir, ["config", "commit.gpgsign", "false"]);
  await runGit(repoDir, ["add", "-A"]);
  await runGit(repoDir, ["commit", "-m", "base commit"]);

  await runGit(repoDir, ["checkout", "-b", "feat"]);
  await Promise.all([
    writeFile(join(repoDir, "docs/requirements/auth.md"), INITIAL_AUTH_MARKDOWN),
    writeFile(join(repoDir, "docs/architecture/flow.puml"), FLOW_PUML),
    writeFile(join(repoDir, "src/service.rs"), INITIAL_SERVICE_RS),
    writeFile(join(repoDir, "README.md"), "# Lens Verification Fixture\n\nUpdated readme.\n"),
  ]);
  await runGit(repoDir, ["add", "-A"]);
  await runGit(repoDir, ["commit", "-m", "feature changes"]);

  const plantUml = await startStubPlantUmlServer();
  const env = {
    ...process.env,
    HOME: homeDir,
    XDG_RUNTIME_DIR: runtimeDir,
    LENS_STATE_DIR: stateDir,
    LENS_PLANTUML_SERVER: plantUml.url,
    PATH: `${binDir}:${process.env.PATH || ""}`,
  };

  async function openViewer(targetPath, receipt) {
    const result = recordCommand(receipt, await runCommand(binaryPath, [targetPath], { env }));
    assert(
      result.exitCode === 0,
      `lens ${targetPath} failed (${result.exitCode}): ${result.stderr}`,
    );
    const url = result.stdout.trim();
    assert(url.startsWith("http://127.0.0.1:"), `Unexpected viewer URL: ${url}`);
    return url;
  }

  async function openReview(receipt) {
    for (let attempt = 0; attempt < REVIEW_RETRY_ATTEMPTS; attempt += 1) {
      const result = recordCommand(
        receipt,
        await runCommand(binaryPath, ["review", repoDir, "--base", "main"], { env }),
      );
      if (result.exitCode === 0) {
        const url = result.stdout.trim();
        assert(url.startsWith("http://127.0.0.1:"), `Unexpected review URL: ${url}`);
        return url;
      }
      if (
        result.stderr.includes(STOPPING_STDERR_MARKER) &&
        attempt < REVIEW_RETRY_ATTEMPTS - 1
      ) {
        await delay(REVIEW_RETRY_DELAY_MS);
        continue;
      }
      throw new Error(`lens review failed (${result.exitCode}): ${result.stderr}`);
    }
    throw new Error("lens review did not succeed after retrying background stop");
  }

  async function exportReview(flags, receipt) {
    return recordCommand(
      receipt,
      await runCommand(binaryPath, ["review", "export", repoDir, ...flags], { env }),
    );
  }

  async function stopLens(receipt) {
    const result = await runCommand(binaryPath, ["stop"], { env });
    if (receipt) {
      recordCommand(receipt, result);
    }
    return result;
  }

  async function readOpenedUrls() {
    if (!existsSync(openedUrlsPath)) {
      return [];
    }
    const content = await readFile(openedUrlsPath, "utf8");
    return content
      .split("\n")
      .map((line) => line.trim())
      .filter((line) => line.length > 0);
  }

  return {
    rootDir,
    repoDir,
    stateDir,
    env,
    plantUml,
    openViewer,
    openReview,
    exportReview,
    stopLens,
    readOpenedUrls,
  };
}

function createReceipt(surfaceId, binaryPath) {
  return {
    surfaceId,
    status: "pending",
    timestamp: new Date().toISOString(),
    binaryPath,
    commands: [],
    httpChecks: [],
    consoleErrors: [],
    unexpectedHttpResponses: [],
    pageErrors: [],
    openedUrls: [],
    sandboxCleaned: false,
    artifacts: [],
  };
}

async function launchPage(chromium, receipt) {
  const browser = await chromium.launch({
    channel: "chrome",
    headless: true,
  });
  const context = await browser.newContext({ viewport: VIEWPORT });
  const page = await context.newPage();

  page.on("response", (response) => {
    const status = response.status();
    if (status === 401 || status === 409) {
      receipt.unexpectedHttpResponses.push({
        url: response.url(),
        status,
      });
    }
  });
  page.on("console", (message) => {
    if (message.type() === "error") {
      receipt.consoleErrors.push(message.text());
    }
  });
  page.on("pageerror", (error) => {
    receipt.pageErrors.push(error.message || String(error));
  });

  return { browser, context, page };
}

async function waitForRichDocument(page, options = {}) {
  const requireMermaid = options.requireMermaid !== false;
  const requireKatex = options.requireKatex !== false;
  const requirePlantUml = options.requirePlantUml !== false;

  if (requireKatex) {
    await page.locator(".katex").first().waitFor({ state: "visible", timeout: BANNER_TIMEOUT_MS });
  }
  if (requireMermaid) {
    await page
      .locator(".mermaid-target svg")
      .first()
      .waitFor({ state: "visible", timeout: BANNER_TIMEOUT_MS });
  }
  if (requirePlantUml) {
    await waitForPlantUmlImages(page);
  }
}

async function waitForPlantUmlImages(page) {
  const images = page.locator("img[data-diagram]");
  await images.first().waitFor({ state: "attached", timeout: BANNER_TIMEOUT_MS });
  await page.waitForFunction(
    () => {
      const nodes = Array.from(document.querySelectorAll("img[data-diagram]"));
      return nodes.length > 0 && nodes.every((img) => img.complete && img.naturalWidth > 0);
    },
    undefined,
    { timeout: BANNER_TIMEOUT_MS },
  );
}

async function waitForVisible(locator, description) {
  await locator.waitFor({ state: "visible", timeout: BANNER_TIMEOUT_MS });
  assert(await locator.isVisible(), `Expected visible element: ${description}`);
}

async function waitForCondition(predicate, description, timeoutMs = BANNER_TIMEOUT_MS) {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    if (await predicate()) {
      return;
    }
    await delay(100);
  }
  throw new Error(`Timed out waiting for condition: ${description}`);
}

async function saveScreenshot(page, surfaceDir, fileName, artifactPaths) {
  const targetPath = join(surfaceDir, fileName);
  await page.screenshot({ path: targetPath, fullPage: true });
  artifactPaths.push(targetPath);
}

async function saveAriaSnapshot(page, surfaceDir, artifactPaths) {
  const targetPath = join(surfaceDir, "aria-snapshot.yaml");
  const snapshot = await page.locator("body").ariaSnapshot();
  await writeFile(targetPath, `${snapshot}\n`, "utf8");
  artifactPaths.push(targetPath);
}

async function finalizeSurface(surfaceDir, receipt, artifactPaths) {
  const proofPath = join(surfaceDir, "proof.json");
  const inventory = [];
  for (const filePath of artifactPaths) {
    const info = await stat(filePath);
    inventory.push({ path: filePath, bytes: info.size });
  }
  const proofEntry = { path: proofPath, bytes: 0 };
  receipt.artifacts = [...inventory, proofEntry];
  for (let attempt = 0; attempt < 5; attempt += 1) {
    const serialized = `${JSON.stringify(receipt, null, 2)}\n`;
    const actualBytes = Buffer.byteLength(serialized, "utf8");
    if (proofEntry.bytes === actualBytes) {
      await writeFile(proofPath, serialized, "utf8");
      return;
    }
    proofEntry.bytes = actualBytes;
  }
  await writeFile(proofPath, `${JSON.stringify(receipt, null, 2)}\n`, "utf8");
}

function assertCleanErrors(receipt) {
  assert(
    receipt.unexpectedHttpResponses.length === 0,
    `Unexpected HTTP 401/409 responses detected: ${receipt.unexpectedHttpResponses
      .map((entry) => `${entry.status} ${entry.url}`)
      .join(" | ")}`,
  );
  assert(
    receipt.consoleErrors.length === 0,
    `Console errors detected: ${receipt.consoleErrors.join(" | ")}`,
  );
  assert(
    receipt.pageErrors.length === 0,
    `Page errors detected: ${receipt.pageErrors.join(" | ")}`,
  );
}

async function executeSurface(surfaceId, options, runner) {
  const surfaceDir = join(options.artifactsDir, surfaceId);
  await mkdir(surfaceDir, { recursive: true });
  const receipt = createReceipt(surfaceId, options.binaryPath);
  const artifactPaths = [];
  let sandbox = null;
  let browser = null;
  let primaryError = null;
  let stopError = null;

  try {
    await ensureBinary(options.binaryPath);
    sandbox = await createSandbox(options.binaryPath);
    const chromium = loadChromium();
    const launched = await launchPage(chromium, receipt);
    browser = launched.browser;
    await runner({
      surfaceDir,
      receipt,
      artifactPaths,
      sandbox,
      browser,
      page: launched.page,
    });
    assertCleanErrors(receipt);
    receipt.status = "passed";
  } catch (error) {
    primaryError = error;
    receipt.status = "failed";
    receipt.error = error instanceof Error ? error.message : String(error);
  } finally {
    if (sandbox) {
      try {
        receipt.openedUrls = await sandbox.readOpenedUrls();
      } catch (_error) {
        receipt.openedUrls = [];
      }
      try {
        const stopResult = await sandbox.stopLens(receipt);
        if (stopResult.exitCode !== 0) {
          stopError = new Error(
            `lens stop failed (${stopResult.exitCode}): ${stopResult.stderr}`,
          );
        }
      } catch (error) {
        stopError = error;
      }
    }
    if (browser) {
      await browser.close();
    }
    if (sandbox) {
      await sandbox.plantUml.close();
      await rm(sandbox.rootDir, { recursive: true, force: true });
      receipt.sandboxCleaned = !existsSync(sandbox.rootDir);
      if (!receipt.sandboxCleaned && !primaryError) {
        primaryError = new Error(`Sandbox directory was not cleaned: ${sandbox.rootDir}`);
        receipt.status = "failed";
        receipt.error = primaryError.message;
      }
    }
    if (!primaryError && stopError) {
      primaryError = stopError;
      receipt.status = "failed";
      receipt.error = stopError.message;
    }
    await finalizeSurface(surfaceDir, receipt, artifactPaths);
  }

  if (primaryError) {
    throw primaryError;
  }
  return receipt;
}

async function runDoctor(options) {
  return executeSurface("doctor", options, async ({ receipt, sandbox, browser, page }) => {
    receipt.browserVersion = browser.version();
    const url = await sandbox.openReview(receipt);
    const response = await page.goto(url, { waitUntil: "load" });
    assert(response !== null, "Expected navigation response from lens review");
    recordHttpCheck(receipt, url, "GET", response.status(), 200);
    await waitForVisible(page.locator("#review-branch"), "review branch label");
    receipt.openedUrlCaptured = (await sandbox.readOpenedUrls()).length > 0;
  });
}

async function runProveViewer(options) {
  return executeSurface("viewer-document", options, async ({ surfaceDir, receipt, artifactPaths, sandbox, page }) => {
    const targetPath = join(sandbox.repoDir, "docs/requirements/auth.md");
    const url = await sandbox.openViewer(targetPath, receipt);
    const parsedUrl = new URL(url);

    for (const unauthPath of ["/", "/document-content.css", "/viewer-media.js", "/app.js"]) {
      const checkUrl = `${parsedUrl.origin}${unauthPath}`;
      const unauthRes = await fetch(checkUrl);
      recordHttpCheck(receipt, checkUrl, "GET", unauthRes.status, 401);
    }

    const response = await page.goto(url, { waitUntil: "load" });
    assert(response !== null, "Expected navigation response from lens viewer");
    recordHttpCheck(receipt, url, "GET", response.status(), 200);

    await waitForVisible(page.locator(".document-metadata"), "frontmatter metadata table");
    await waitForRichDocument(page);
    await saveScreenshot(page, surfaceDir, "markdown-view.png", artifactPaths);
    await saveAriaSnapshot(page, surfaceDir, artifactPaths);

    const sourceLink = page.getByRole("link", { name: "Service implementation" });
    await waitForVisible(sourceLink, "Service implementation source link");
    await sourceLink.click();
    await waitForVisible(page.locator(".source-table"), "source view table");
    await waitForVisible(page.locator("#L1"), "source line 1");
    await waitForVisible(page.getByRole("link", { name: "← Documentation" }), "return documentation link");
    await saveScreenshot(page, surfaceDir, "source-view.png", artifactPaths);
  });
}

async function runProveWorkbench(options) {
  return executeSurface("review-workbench", options, async ({ surfaceDir, receipt, artifactPaths, sandbox, page }) => {
    const url = await sandbox.openReview(receipt);
    const response = await page.goto(url, { waitUntil: "load" });
    assert(response !== null, "Expected navigation response from lens review");
    recordHttpCheck(receipt, url, "GET", response.status(), 200);

    const authLink = page.locator('.review-file-link[data-file-path="docs/requirements/auth.md"]');
    await waitForVisible(authLink, "auth.md sidebar link");
    const groupTitles = await page.locator(".review-group-title").allTextContents();
    assert(
      groupTitles[0] === "Specs & Docs" && groupTitles[1] === "Code & Tests",
      `Expected Docs-first sidebar grouping, got: ${JSON.stringify(groupTitles)}`,
    );

    await authLink.click();
    await waitForRichDocument(page);
    const overviewSection = page.locator('section.review-section[data-section-key*="Overview"]');
    await waitForVisible(overviewSection, "Overview review section");
    await overviewSection.getByRole("button", { name: "Mark Reviewed" }).click();
    await waitForCondition(
      async () => (await overviewSection.getAttribute("data-section-state")) === "reviewed",
      "Overview section reviewed state",
    );
    await saveScreenshot(page, surfaceDir, "docs-markdown.png", artifactPaths);
    await saveAriaSnapshot(page, surfaceDir, artifactPaths);

    const pumlLink = page.locator('.review-file-link[data-file-path="docs/architecture/flow.puml"]');
    await waitForVisible(pumlLink, "flow.puml sidebar link");
    await pumlLink.click();
    const diagramTab = page.getByRole("tab", { name: "Diagram" });
    await waitForVisible(diagramTab, "Diagram tab");
    assert(
      (await diagramTab.getAttribute("aria-selected")) === "true",
      "Expected Diagram tab to be selected initially",
    );
    await waitForPlantUmlImages(page);
    await saveScreenshot(page, surfaceDir, "puml-diagram.png", artifactPaths);

    const sourceTab = page.getByRole("tab", { name: "Source" });
    await sourceTab.click();
    assert(
      (await sourceTab.getAttribute("aria-selected")) === "true",
      "Expected Source tab to be selected after click",
    );
    await waitForVisible(
      page.locator('.puml-panel[data-puml-panel="source"] .source-table'),
      "PlantUML source table",
    );
    await saveScreenshot(page, surfaceDir, "puml-source.png", artifactPaths);

    const rsLink = page.locator('.review-file-link[data-file-path="src/service.rs"]');
    await waitForVisible(rsLink, "service.rs sidebar link");
    await rsLink.click();
    await waitForVisible(page.locator(".source-table #L2"), "service.rs line 2");
    await saveScreenshot(page, surfaceDir, "source-view.png", artifactPaths);
  });
}

async function runProveLiveUpdates(options) {
  return executeSurface("review-live-updates", options, async ({ surfaceDir, receipt, artifactPaths, sandbox, page }) => {
    const url = await sandbox.openReview(receipt);
    const response = await page.goto(url, { waitUntil: "load" });
    assert(response !== null, "Expected navigation response from lens review");
    recordHttpCheck(receipt, url, "GET", response.status(), 200);

    const authLink = page.locator('.review-file-link[data-file-path="docs/requirements/auth.md"]');
    await waitForVisible(authLink, "auth.md sidebar link");
    await authLink.click();
    await waitForRichDocument(page);

    const overviewSection = page.locator('section.review-section[data-section-key*="Overview"]');
    const rulesSection = page.locator('section.review-section[data-section-key*="Rules"]');
    await overviewSection.getByRole("button", { name: "Mark Reviewed" }).click();
    await waitForCondition(
      async () => (await overviewSection.getAttribute("data-section-state")) === "reviewed",
      "Overview section reviewed state",
    );
    await rulesSection.getByRole("button", { name: "Mark Reviewed" }).click();
    await waitForCondition(
      async () => (await rulesSection.getAttribute("data-section-state")) === "reviewed",
      "Rules section reviewed state",
    );

    const details = rulesSection.locator("details").first();
    await details.locator("summary").click();
    await waitForCondition(
      () => details.evaluate((el) => el.open),
      "Rules details block opened",
    );

    await rulesSection.getByRole("button", { name: "Add Comment" }).click();
    const draftBox = rulesSection.locator("textarea[data-draft-key]");
    const draftText = "Unsaved draft thought on rules";
    await draftBox.fill(draftText);
    await draftBox.focus();

    await writeFile(
      join(sandbox.repoDir, "docs/requirements/auth.md"),
      UPDATED_RULES_AUTH_MARKDOWN,
    );

    const updateBanner = page.locator('.review-banner[data-banner-kind="update"]');
    await waitForVisible(updateBanner, "worktree_updated banner");
    await saveScreenshot(page, surfaceDir, "update-banner.png", artifactPaths);

    await updateBanner.getByRole("button", { name: "Apply & Stay Here" }).click();
    await waitForCondition(
      async () => (await updateBanner.count()) === 0,
      "update banner cleared after apply",
    );

    assert(
      (await overviewSection.getAttribute("data-section-state")) === "reviewed",
      "Expected Overview to remain reviewed",
    );
    assert(
      (await rulesSection.getAttribute("data-section-state")) === "updated",
      "Expected Rules to transition to updated",
    );
    assert(
      await rulesSection.locator("details").first().evaluate((el) => el.open),
      "Expected details block to stay open after apply",
    );
    assert(
      (await rulesSection.locator("textarea[data-draft-key]").inputValue()) === draftText,
      "Expected unsaved draft comment text to persist after apply",
    );
    await waitForRichDocument(page);
    await saveScreenshot(page, surfaceDir, "after-apply-stay.png", artifactPaths);

    await runGit(sandbox.repoDir, ["checkout", "-b", "other-branch"], receipt);
    const branchBanner = page.locator('.review-banner[data-banner-kind="branch"]');
    await waitForVisible(branchBanner, "branch_changed banner");
    await saveScreenshot(page, surfaceDir, "branch-freeze-banner.png", artifactPaths);
    await saveAriaSnapshot(page, surfaceDir, artifactPaths);

    await branchBanner.getByRole("button", { name: "Switch Review Context" }).click();
    await waitForCondition(
      async () => (await branchBanner.count()) === 0,
      "branch banner cleared after context switch",
    );
    await waitForCondition(
      async () => (await page.locator("#review-branch").textContent()) === "refs/heads/other-branch",
      "branch header updated to refs/heads/other-branch",
    );
    await delay(200);
    await saveScreenshot(page, surfaceDir, "after-switch-context.png", artifactPaths);
  });
}

async function runProveComments(options) {
  return executeSurface("review-comments-export", options, async ({ surfaceDir, receipt, artifactPaths, sandbox, page }) => {
    const url = await sandbox.openReview(receipt);
    const response = await page.goto(url, { waitUntil: "load" });
    assert(response !== null, "Expected navigation response from lens review");
    recordHttpCheck(receipt, url, "GET", response.status(), 200);

    await page.locator('.review-file-link[data-file-path="docs/requirements/auth.md"]').click();
    const rulesSection = page.locator('section.review-section[data-section-key*="Rules"]');
    await waitForVisible(rulesSection, "Rules review section");
    await rulesSection.getByRole("button", { name: "Add Comment" }).click();
    await rulesSection.getByLabel("Comment severity").selectOption("Blocker");
    await rulesSection.locator("textarea[data-draft-key]").fill("Clarify token rotation.");
    await rulesSection.getByRole("button", { name: "Save Draft" }).click();
    await waitForVisible(
      rulesSection.locator(".review-comment-card").filter({ hasText: "Clarify token rotation." }),
      "saved section draft comment",
    );

    await page.locator('.review-file-link[data-file-path="src/service.rs"]').click();
    await waitForVisible(page.locator("tr#L2 td.line-num a"), "service.rs line 2 anchor");
    await page.locator("tr#L2 td.line-num a").click();
    const lineForm = page.locator(".review-line-comments-row form");
    await waitForVisible(lineForm, "line comment form");
    await lineForm.getByLabel("Comment severity").selectOption("Question");
    await lineForm.locator("textarea[data-draft-key]").fill("Check error handling on line 2.");
    await lineForm.getByRole("button", { name: "Save Draft" }).click();
    await waitForVisible(
      page.locator(".review-comment-card").filter({ hasText: "Check error handling on line 2." }),
      "saved line draft comment",
    );

    const draftExport = await sandbox.exportReview(["--json"], receipt);
    assert(draftExport.exitCode === 0, `draft export failed: ${draftExport.stderr}`);
    const draftPayload = JSON.parse(draftExport.stdout);
    assert(
      draftPayload.comments.length === 0,
      `Expected 0 published comments before publish, got ${draftPayload.comments.length}`,
    );

    await page.getByRole("button", { name: "Publish All Drafts" }).click();
    await waitForVisible(
      page.locator(".review-comment-state-published"),
      "published comment badge",
    );
    await saveScreenshot(page, surfaceDir, "comments-published.png", artifactPaths);

    const lineCard = page.locator(".review-line-comments-row .review-comment-card");
    await lineCard.getByRole("button", { name: "Resolve" }).click();
    const resolvedToggle = page.getByRole("button", { name: "Show Resolved (1)" });
    await waitForVisible(resolvedToggle, "Show Resolved (1) toggle");

    const resolvedDefaultExport = await sandbox.exportReview(["--json"], receipt);
    assert(resolvedDefaultExport.exitCode === 0, `default export with resolved failed: ${resolvedDefaultExport.stderr}`);
    const resolvedDefaultPayload = JSON.parse(resolvedDefaultExport.stdout);
    assert(
      resolvedDefaultPayload.comments.length === 1,
      `Expected 1 unresolved published comment, got ${resolvedDefaultPayload.comments.length}`,
    );

    const resolvedIncludedExport = await sandbox.exportReview(["--json", "--include-resolved"], receipt);
    assert(resolvedIncludedExport.exitCode === 0, `include-resolved export failed: ${resolvedIncludedExport.stderr}`);
    const resolvedIncludedPayload = JSON.parse(resolvedIncludedExport.stdout);
    assert(
      resolvedIncludedPayload.comments.length === 2,
      `Expected 2 published comments with --include-resolved, got ${resolvedIncludedPayload.comments.length}`,
    );

    await page.getByRole("button", { name: "Export Review" }).click();
    const exportDialog = page.getByRole("dialog", { name: "Export Review for Agent" });
    await waitForVisible(exportDialog, "export review modal");
    const includeResolvedCheckbox = exportDialog.getByRole("checkbox", { name: "Include resolved" });
    const preview = exportDialog.locator("[data-export-preview]");
    assert(!(await includeResolvedCheckbox.isChecked()), "Expected Include resolved unchecked by default");
    await waitForCondition(async () => {
      const text = (await preview.textContent()) || "";
      return text.includes("Clarify token rotation.") && !text.includes("Check error handling on line 2.");
    }, "export preview excludes resolved comment by default");
    await includeResolvedCheckbox.check();
    await waitForCondition(async () => {
      const text = (await preview.textContent()) || "";
      return text.includes("Clarify token rotation.") && text.includes("Check error handling on line 2.");
    }, "export preview includes resolved comment when checked");
    await saveScreenshot(page, surfaceDir, "export-modal.png", artifactPaths);
    await saveAriaSnapshot(page, surfaceDir, artifactPaths);
    await exportDialog.getByRole("button", { name: "Close" }).click();

    await resolvedToggle.click();
    await waitForVisible(page.locator("[data-resolved-list] .review-comment-card"), "resolved comment card");
    await page.locator("[data-resolved-list]").getByRole("button", { name: "Reopen" }).click();
    await waitForVisible(
      page.locator(".review-line-comments-row .review-comment-card"),
      "reopened line comment card",
    );

    const jsonExport = await sandbox.exportReview(["--json"], receipt);
    assert(jsonExport.exitCode === 0, `json export failed: ${jsonExport.stderr}`);
    const exported = JSON.parse(jsonExport.stdout);
    assert(exported.schema_version === 1, `Expected schema_version 1, got ${exported.schema_version}`);
    assert(exported.comments.length === 2, `Expected 2 published comments, got ${exported.comments.length}`);

    const mdExport = await sandbox.exportReview(["--markdown"], receipt);
    assert(mdExport.exitCode === 0, `markdown export failed: ${mdExport.stderr}`);
    assert(mdExport.stdout.includes("Clarify token rotation."), "Markdown export missing section comment");
    assert(mdExport.stdout.includes("Check error handling on line 2."), "Markdown export missing line comment");

    await writeFile(join(sandbox.repoDir, "src/service.rs"), UPDATED_SERVICE_RS);
    const updateBanner = page.locator('.review-banner[data-banner-kind="update"]');
    await waitForVisible(updateBanner, "update banner after editing line 2");
    await updateBanner.getByRole("button", { name: "Apply & Stay Here" }).click();
    await waitForVisible(page.locator(".review-orphaned-panel"), "orphaned comments panel");
    await saveScreenshot(page, surfaceDir, "orphaned-panel.png", artifactPaths);

    const stopBeforeReopen = await sandbox.stopLens(receipt);
    assert(stopBeforeReopen.exitCode === 0, `lens stop failed before reopen: ${stopBeforeReopen.stderr}`);
    const reopenedUrl = await sandbox.openReview(receipt);
    const reopenResponse = await page.goto(reopenedUrl, { waitUntil: "load" });
    assert(reopenResponse !== null, "Expected navigation response after reopen");
    recordHttpCheck(receipt, reopenedUrl, "GET", reopenResponse.status(), 200);
    await page.locator('.review-file-link[data-file-path="src/service.rs"]').click();
    await waitForCondition(async () => {
      const text = (await page.locator(".review-orphaned-panel").textContent()) || "";
      return text.includes("Check error handling on line 2.");
    }, "orphaned comment persisted after stop and reopen");

    const statusResult = await runGit(sandbox.repoDir, ["status", "--porcelain"], receipt);
    assert(
      statusResult.stdout.trim() === "M src/service.rs",
      `Expected only M src/service.rs in git status, got: ${JSON.stringify(statusResult.stdout)}`,
    );
  });
}

async function runProveAll(options) {
  await runProveViewer(options);
  await runProveWorkbench(options);
  await runProveLiveUpdates(options);
  await runProveComments(options);
}

async function main() {
  const options = parseArgs(process.argv);
  const handler = SUBCOMMANDS.get(options.subcommand);
  await handler(options);
}

main().catch((error) => {
  process.stderr.write(`${error instanceof Error ? error.stack || error.message : String(error)}\n`);
  process.exitCode = 1;
});
