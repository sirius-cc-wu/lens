import { mkdir, readFile, writeFile } from 'node:fs/promises';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { build, formatMessages } from 'esbuild';

const repoRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');

const entries = [
  {
    source: 'web/src/viewer/viewer-media.ts',
    output: 'src/viewer/assets/viewer-media.js',
  },
  {
    source: 'web/src/viewer/app.ts',
    output: 'src/viewer/assets/app.js',
  },
  {
    source: 'web/src/review/review-preservation.ts',
    output: 'src/viewer/assets/review-preservation.js',
  },
  {
    source: 'web/src/review/review-sse.ts',
    output: 'src/viewer/assets/review-sse.js',
  },
  {
    source: 'web/src/review/review-export-modal.ts',
    output: 'src/viewer/assets/review-export-modal.js',
  },
  {
    source: 'web/src/review/review-comments.ts',
    output: 'src/viewer/assets/review-comments.js',
  },
  {
    source: 'web/src/review/review-ui.ts',
    output: 'src/viewer/assets/review-ui.js',
  },
  {
    source: 'web/src/review/review-diff.ts',
    output: 'src/viewer/assets/review-diff.js',
  },
  {
    source: 'web/src/review/review-lightbox.ts',
    output: 'src/viewer/assets/review-lightbox.js',
  },
  {
    source: 'web/src/review/review.ts',
    output: 'src/viewer/assets/review.js',
  },
];

async function compileEntry(entry) {
  const banner = `// Generated from ${entry.source} by npm run web:build — do not edit directly.`;
  const result = await build({
    absWorkingDir: repoRoot,
    entryPoints: [entry.source],
    bundle: true,
    format: 'iife',
    target: 'es2022',
    charset: 'utf8',
    write: false,
    banner: { js: banner },
  });
  if (result.warnings.length > 0) {
    const formatted = await formatMessages(result.warnings, {
      kind: 'warning',
      color: false,
    });
    throw new Error(`esbuild produced warnings for ${entry.source}:\n${formatted.join('\n')}`);
  }
  const outputFile = result.outputFiles[0];
  if (!outputFile) {
    throw new Error(`No output produced for ${entry.source}`);
  }
  return outputFile.contents;
}

function parseMode(args) {
  if (args.length === 0) {
    return 'build';
  }
  if (args.length === 1 && args[0] === '--check') {
    return 'check';
  }
  throw new Error(`Unexpected arguments: ${args.join(' ')}. Usage: node scripts/build-web.mjs [--check]`);
}

async function run() {
  const mode = parseMode(process.argv.slice(2));
  const checkOnly = mode === 'check';
  const drifted = [];

  for (const entry of entries) {
    const compiled = await compileEntry(entry);
    const outputPath = path.join(repoRoot, entry.output);

    if (checkOnly) {
      let existing;
      try {
        existing = await readFile(outputPath);
      } catch (error) {
        if (error && typeof error === 'object' && 'code' in error && error.code === 'ENOENT') {
          drifted.push(`${entry.output} (missing)`);
          continue;
        }
        throw error;
      }
      if (!Buffer.from(compiled).equals(existing)) {
        drifted.push(`${entry.output} (out of date)`);
      }
    } else {
      await mkdir(path.dirname(outputPath), { recursive: true });
      await writeFile(outputPath, compiled);
    }
  }

  if (checkOnly && drifted.length > 0) {
    console.error(`Generated viewer bundles are out of date:\n${drifted.map((item) => `  - ${item}`).join('\n')}`);
    console.error('Run `npm run web:build` to regenerate them.');
    process.exitCode = 1;
  }
}

await run();
