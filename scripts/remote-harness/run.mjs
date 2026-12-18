#!/usr/bin/env node
// One entry point: brings the local Remote stack up, runs the browser specs, and always tears
// everything down (processes, Supabase containers and volumes), even on failure or Ctrl-C.
//
//   node scripts/remote-harness/run.mjs [--keep-up] [-- <playwright args>]
//
// Needs Docker, Node 22, `cargo build -p noyce` output (NOYCE_BINARY or CARGO_TARGET_DIR) and
// `npm ci` in web/ with Playwright browsers installed.
import { spawn } from 'node:child_process';
import path from 'node:path';
import { repoRoot, outDir } from './config.mjs';
import { up, down } from './stack.mjs';

const args = process.argv.slice(2);
const keepUp = args.includes('--keep-up');
const rest = args.includes('--') ? args.slice(args.indexOf('--') + 1) : [];

import { mkdirSync, writeFileSync } from 'node:fs';
mkdirSync(outDir, { recursive: true });
writeFileSync(path.join(outDir, 'run.pid'), String(process.pid));

let tearingDown = null;
const teardown = () => (tearingDown ??= down());
for (const signal of ['SIGINT', 'SIGTERM']) {
  process.on(signal, () => void teardown().finally(() => process.exit(130)));
}

for (const event of ['uncaughtException', 'unhandledRejection']) {
  process.on(event, (error) => { console.error(`[harness] ${event}: ${error?.stack || error}`); void teardown().finally(() => process.exit(1)); });
}

let code = 1;
try {
  const state = await up();
  console.log(`[harness] stack up: console ${state.consoleUrl}, relay ${state.relayUrl}, supabase ${state.supabaseUrl}`);
  if (keepUp) {
    console.log('[harness] --keep-up: press Ctrl-C to tear down');
    await new Promise(() => {});
  }
  code = await new Promise((resolve) => {
    const child = spawn(process.platform === 'win32' ? 'npx.cmd' : 'npx', ['playwright', 'test', '--config', 'playwright.remote.config.ts', ...rest.map((arg) => (process.platform === 'win32' && /\s/.test(arg) ? `"${arg}"` : arg))], {
      cwd: path.join(repoRoot, 'web'),
      stdio: 'inherit',
      shell: process.platform === 'win32',
      env: { ...process.env, HARNESS_STATE: path.join(outDir, 'state.json'), HARNESS_OUT: outDir },
    });
    child.on('exit', (status) => resolve(status ?? 1));
  });
} catch (error) {
  console.error(`[harness] failed: ${error.stack || error.message}`);
} finally {
  await teardown();
}
process.exit(code);
