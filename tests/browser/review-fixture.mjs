import { spawn } from "node:child_process";
import { once } from "node:events";
import { chmod, mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";

async function writeFixtureFiles(repoDir, files) {
  for (const [relativePath, content] of Object.entries(files)) {
    const fullPath = join(repoDir, relativePath);
    await mkdir(dirname(fullPath), { recursive: true });
    await writeFile(fullPath, content);
  }
}

export async function startReviewFixture({
  tempPrefix = "lens-review-browser-",
  baseBranch = "main",
  featureBranch = "feat",
  baseFiles = {},
  featureFiles = {},
} = {}) {
  const rootDir = await mkdtemp(join(tmpdir(), tempPrefix));
  const repoDir = join(rootDir, "repo");
  const binDir = join(rootDir, "bin");
  const runtimeDir = join(rootDir, "runtime");
  const stateDir = join(rootDir, "state");
  const homeDir = join(rootDir, "home");
  await Promise.all([
    mkdir(repoDir, { recursive: true }),
    mkdir(binDir, { recursive: true }),
    mkdir(runtimeDir, { recursive: true }),
    mkdir(homeDir, { recursive: true }),
  ]);
  await chmod(runtimeDir, 0o700);
  await writeFile(join(binDir, "xdg-open"), "#!/bin/sh\nexit 0\n");
  await chmod(join(binDir, "xdg-open"), 0o755);

  await writeFixtureFiles(repoDir, baseFiles);
  await runGit(repoDir, ["init", "-b", baseBranch]);
  await runGit(repoDir, ["config", "user.name", "Lens Test"]);
  await runGit(repoDir, ["config", "user.email", "lens-test@example.com"]);
  await runGit(repoDir, ["config", "commit.gpgsign", "false"]);
  await runGit(repoDir, ["add", "-A"]);
  await runGit(repoDir, ["commit", "-m", "base commit"]);

  await runGit(repoDir, ["checkout", "-b", featureBranch]);
  await writeFixtureFiles(repoDir, featureFiles);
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
      const result = await runCommand(lensBinary, ["review", repoDir, "--base", baseBranch], {
        env,
      });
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

export async function startRenderer() {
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

export async function runGit(cwd, args) {
  const result = await runCommand("git", ["-C", cwd, ...args], {});
  if (result.status !== 0) {
    throw new Error(`git ${args.join(" ")} failed (${result.status}): ${result.stderr}`);
  }
  return result.stdout;
}

export function runCommand(command, args, options) {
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
