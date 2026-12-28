import { mkdir, readFile, writeFile } from 'node:fs/promises';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { build } from 'esbuild';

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
];

async function compileEntry(entry) {
  const banner = `// Generated from ${entry.source} by npm run web:build — do not edit directly.`;
  const result = await build({
    entryPoints: [path.join(repoRoot, entry.source)],
    bundle: true,
    format: 'iife',
    target: 'es2022',
    charset: 'utf8',
    write: false,
    banner: { js: banner },
  });
  const outputFile = result.outputFiles[0];
  if (!outputFile) {
    throw new Error(`No output produced for ${entry.source}`);
  }
  return outputFile.contents;
}

async function run() {
  const checkOnly = process.argv.includes('--check');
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
