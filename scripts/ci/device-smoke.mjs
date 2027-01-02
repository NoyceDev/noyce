#!/usr/bin/env node
// Drives the real `noyce` binary: starts a daemon on a throwaway home, binds a device the way
// the Device pane does, then calls the `noyce_device` MCP tool over stdio (status, screenshot,
// tap, ...). Screenshots are written to --out. Exits non-zero on the first failed check.
import { spawn } from 'node:child_process';
import { mkdtempSync, mkdirSync, readFileSync, writeFileSync, existsSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';

const args = Object.fromEntries(
  process.argv.slice(2).reduce((acc, a, i, all) => {
    if (a.startsWith('--')) acc.push([a.slice(2), all[i + 1]]);
    return acc;
  }, []),
);
const binary = args.binary;
const kind = args.platform ?? 'android';
const device = args.device;
const app = args.app ?? '';
const out = path.resolve(args.out ?? 'device-artifacts');
const apk = args.apk ?? '';
const repo = path.resolve(args.repo ?? '.');
const port = Number(args.port ?? 41799);
const stateful = args.tap !== 'false';
if (!binary || !device) {
  console.error('usage: device-smoke.mjs --binary <noyce> --device <serial|udid> [--platform android|ios] [--app id] [--apk path] [--out dir]');
  process.exit(2);
}
mkdirSync(out, { recursive: true });
const home = mkdtempSync(path.join(tmpdir(), 'noyce-device-smoke-'));
// No update check and no price list download: this run asks the website for nothing.
const env = { ...process.env, NOYCE_HOME: home, NOYCE_AUTO_UPDATE: '0' };
const daemon = spawn(binary, ['daemon', '--port', String(port)], { env, stdio: 'inherit' });
let mcp;
const exited = (child) =>
  !child || child.exitCode !== null || child.signalCode !== null
    ? Promise.resolve()
    : new Promise((resolve) => child.once('exit', resolve));
// The daemon works from its data folder (`home`), and Windows cannot remove a folder a process
// is still in: wait for both to exit before deleting it.
const cleanup = async () => {
  mcp?.kill();
  daemon.kill();
  await Promise.all([exited(mcp), exited(daemon)]);
  rmSync(home, { recursive: true, force: true, maxRetries: 5, retryDelay: 500 });
};
const fail = async (msg) => {
  console.error(`FAIL: ${msg}`);
  await cleanup();
  process.exit(1);
};

let info;
for (let i = 0; i < 100 && !info; i += 1) {
  const file = path.join(home, 'daemon.json');
  if (existsSync(file)) {
    try {
      info = JSON.parse(readFileSync(file, 'utf8'));
    } catch {
      /* written atomically soon */
    }
  }
  if (!info) await sleep(200);
}
if (!info) await fail('daemon did not publish daemon.json');

const session = 'ci-device';
const bind = await fetch(`http://127.0.0.1:${info.port}/api/v1/command`, {
  method: 'POST',
  headers: { authorization: `Bearer ${info.token}`, 'content-type': 'application/json' },
  body: JSON.stringify({
    type: 'device_bind',
    session_id: session,
    kind,
    device_id: device,
    target_app: app || undefined,
    repo_root: repo,
  }),
});
const bound = await bind.json();
if (bound.type !== 'device_binding') await fail(`device_bind: ${JSON.stringify(bound)}`);

mcp = spawn(binary, ['mcp-server'], { env, stdio: ['pipe', 'pipe', 'inherit'] });
let buffer = '';
const waiters = new Map();
mcp.stdout.on('data', (chunk) => {
  buffer += chunk;
  let nl;
  while ((nl = buffer.indexOf('\n')) >= 0) {
    const line = buffer.slice(0, nl);
    buffer = buffer.slice(nl + 1);
    if (!line.trim()) continue;
    const msg = JSON.parse(line);
    waiters.get(msg.id)?.(msg);
  }
});
let nextId = 1;
const rpc = (method, params) =>
  new Promise((resolve) => {
    const id = nextId++;
    waiters.set(id, resolve);
    mcp.stdin.write(`${JSON.stringify({ jsonrpc: '2.0', id, method, params })}\n`);
  });
await rpc('initialize', { protocolVersion: '2024-11-05', capabilities: {}, clientInfo: { name: 'ci', version: '0' } });
const callRaw = async (action, extra = {}) => {
  const reply = await rpc('tools/call', { name: 'noyce_device', arguments: { session_id: session, action, ...extra } });
  const result = reply.result;
  if (!result || result.isError) await fail(`${action}: ${JSON.stringify(reply)}`);
  return result;
};
const call = async (action, extra = {}) => (await callRaw(action, extra)).structuredContent;

const status = await call('status');
if (status.bound !== true) await fail(`status not bound: ${JSON.stringify(status)}`);
console.log('status ok', JSON.stringify(status.binding));

const shotResult = await callRaw('screenshot');
// An answer with a picture has its facts as the last text part (Codex would leave the picture out beside structuredContent).
const shot = JSON.parse(shotResult.content.filter((it) => it.type === 'text').at(-1)?.text ?? 'null');
if (!(shot?.device_content?.image_attached === true || Boolean(shot?.device_content?.png_base64))) {
  await fail(`screenshot missing image_attached metadata: ${JSON.stringify(shot)}`);
}
const b64 = shotResult.content?.find((c) => c?.type === 'image' && c?.mimeType === 'image/png' && typeof c?.data === 'string')?.data
  || shot?.device_content?.png_base64;
if (!b64) await fail('screenshot returned no image data');
const png = Buffer.from(b64, 'base64');
if (png.subarray(1, 4).toString() !== 'PNG') await fail('screenshot is not a PNG');
writeFileSync(path.join(out, `${kind}-screenshot.png`), png);
console.log(`screenshot ok (${png.length} bytes)`);

if (stateful) {
  await call('tap', { x: 100, y: 300 });
  console.log('tap ok');
  if (kind === 'android') {
    await call('wait_idle', { timeout_ms: 10000 });
    const tree = await call('ui_tree');
    if (!(tree.device_content?.count > 0)) await fail('ui_tree empty');
    console.log('ui_tree ok');
    if (apk) {
      await call('install', { apk_path: path.resolve(apk) });
      await call('launch');
      console.log('install and launch ok');
    }
  }
}
await cleanup();
console.log('device smoke passed');
