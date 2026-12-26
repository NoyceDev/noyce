import { chmod, mkdtemp, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { expect } from '@playwright/test';
import type { Daemon } from './daemon';

const FIXTURES = path.resolve(__dirname, '..', '..', 'fixtures');

/** Stand-in agents that write as the real ones did when they were recorded. */
export async function standIns(): Promise<string> {
  const bin = await mkdtemp(path.join(tmpdir(), 'noyce-e2e-growing-'));
  const program = async (name: string, body: string) => {
    await writeFile(path.join(bin, name), `#!${process.execPath}\nif (process.argv.includes('--version')) { console.log('${name === 'claude' ? '2.1.358 (Claude Code)' : 'codex-cli 0.179.0'}'); process.exit(0); }\nif (!process.stdin.isTTY) process.exit(1);\nprocess.stdin.setRawMode(true); process.stdin.resume();\nconst fs = require('node:fs');\nconst loop = Boolean(process.env.GROWING_LOOP);\n${body}\n`);
    await chmod(path.join(bin, name), 0o755);
  };
  // Calls the hook Noyce passed for this launch, once for each recorded piece.
  await program('claude', `
const at = process.argv.indexOf('--settings');
const given = at < 0 ? '{}' : process.argv[at + 1];
const hook = JSON.parse(given.trim().startsWith('{') ? given : fs.readFileSync(given, 'utf8')).hooks.MessageDisplay[0].hooks[0];
const pieces = fs.readFileSync(${JSON.stringify(path.join(FIXTURES, 'claude-code', 'v2.1.358', 'message-display-hooks.jsonl'))}, 'utf8').trim().split('\\n').map((line) => JSON.parse(line));
let n = 0;
// The real one has been on the network long before it writes. The first call of a fresh Node takes
// longer than the 50 ms a piece may take, and without its first piece no reply is shown.
fetch(hook.url).catch(() => {});
setTimeout(() => { const timer = setInterval(() => {
  const piece = pieces[n % pieces.length];
  piece.message_id = 'message-' + Math.floor(n / pieces.length);
  const headers = { 'Content-Type': 'application/json' };
  for (const [name, value] of Object.entries(hook.headers)) headers[name] = value.replace(/\\$(\\w+)/g, (_, key) => hook.allowedEnvVars.includes(key) ? process.env[key] || '' : '');
  fetch(hook.url, { method: 'POST', headers, body: JSON.stringify(piece), signal: AbortSignal.timeout(hook.timeout * 1000) }).catch(() => {});
  n += 1;
  if (n === pieces.length && !loop) clearInterval(timer);
}, 250); }, 1500);`);
  // Prints what Codex printed.
  await program('codex', `
const bytes = fs.readFileSync(${JSON.stringify(path.join(FIXTURES, 'codex', 'v0.179', 'growing-reply.pty'))});
let sent = 0;
const timer = setInterval(() => {
  process.stdout.write(bytes.subarray(sent, sent + 600));
  sent += 600;
  if (sent >= bytes.length) { if (loop) sent = 0; else clearInterval(timer); }
}, 50);`);
  return bin;
}

/** Starts an agent in a chat of its own, as the app does. */
export async function launch(daemon: Daemon, agent: string): Promise<string> {
  const started = await fetch(`${daemon.base}/api/v1/sessions/launch`, {
    method: 'POST',
    headers: { Authorization: `Bearer ${daemon.token}`, 'Content-Type': 'application/json' },
    body: JSON.stringify({ agent, repo_path: daemon.home }),
  });
  expect(started.ok, await started.clone().text()).toBe(true);
  return (await started.json() as { session_id: string }).session_id;
}
