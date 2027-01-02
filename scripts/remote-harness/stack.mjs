// Brings the whole local Remote stack up and tears it down: Supabase, relay, console, daemon.
import { spawn, execFile } from 'node:child_process';
import http from 'node:http';
import { mkdir, mkdtemp, readFile, rm, writeFile, cp } from 'node:fs/promises';
import { createWriteStream, existsSync } from 'node:fs';
import path from 'node:path';
import { promisify } from 'node:util';
import { LOCAL_HOST, TEST_USER, ports, repoRoot, harnessDir, outDir } from './config.mjs';
import { startSupabase, stopSupabase, seedUser } from './supabase.mjs';
import { installFakeAgent } from './fake-agent/install.mjs';

const win = process.platform === 'win32';
const npmCmd = win ? 'npm.cmd' : 'npm';
const npxCmd = win ? 'npx.cmd' : 'npx';
const run = promisify(execFile);
const children = [];
const closers = [];
let supabaseDir = null;
let scratch = null;

async function waitFor(label, probe, { tries = 300, delay = 200 } = {}) {
  for (let i = 0; i < tries; i++) {
    try {
      const value = await probe();
      if (value) return value;
    } catch { /* not ready */ }
    await new Promise((resolve) => setTimeout(resolve, delay));
  }
  throw new Error(`${label} did not become ready`);
}

function start(name, command, args, options) {
  const log = createWriteStream(path.join(outDir, `${name}.log`));
  // Own process group, so teardown also reaches grandchildren (npx -> next-server).
  const child = spawn(command, args, { stdio: ['ignore', 'pipe', 'pipe'], detached: !win, ...options });
  child.stdout.pipe(log);
  child.stderr.pipe(log);
  child.on('error', (error) => console.error(`[harness] ${name} failed to start: ${error.message}`));
  children.push({ name, child });
  return child;
}

function binary() {
  if (process.env.NOYCE_BINARY) return path.resolve(process.env.NOYCE_BINARY);
  const target = process.env.CARGO_TARGET_DIR ?? path.join(repoRoot, 'target');
  const found = path.join(target, 'debug', win ? 'noyce.exe' : 'noyce');
  if (!existsSync(found)) throw new Error(`no noyce binary at ${found}; run cargo build -p noyce or set NOYCE_BINARY`);
  return found;
}

async function api(daemon, method, route, body) {
  const response = await fetch(`${daemon.base}${route}`, {
    method,
    headers: { Authorization: `Bearer ${daemon.token}`, 'Content-Type': 'application/json' },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  const text = await response.text();
  if (!response.ok) throw new Error(`${method} ${route} -> ${response.status} ${text.slice(0, 300)}`);
  return text ? JSON.parse(text) : null;
}

async function assertFree(port, name) {
  const taken = await fetch(`http://${LOCAL_HOST}:${port}/`).then(() => true, () => false);
  if (taken) throw new Error(`port ${port} (${name}) is already in use; stop the other process or set HARNESS_*_PORT`);
}

export async function up() {
  await assertFree(ports.relay, 'relay');
  await assertFree(ports.console, 'console');
  await assertFree(ports.daemon, 'daemon');
  await mkdir(outDir, { recursive: true });
  await rm(path.join(outDir, 'state.json'), { force: true });
  // Not under the OS temp folder: the console hides chats in scratch folders.
  scratch = await mkdtemp(path.join(process.env.HARNESS_TMP || outDir, 'run-'));
  supabaseDir = path.join(scratch, 'supabase-project');
  const state = { outDir, scratch };

  // 1. Local account service, migrations applied, throwaway user.
  const sb = await startSupabase(supabaseDir);
  const session = await seedUser(sb);
  Object.assign(state, { supabaseUrl: sb.url, supabaseKey: sb.anonKey, user: TEST_USER, session });

  // 2. Local relay (dev-server needs `ws`; install it outside the repo).
  const deps = path.join(scratch, 'relay-deps');
  await mkdir(deps, { recursive: true });
  await writeFile(path.join(deps, 'package.json'), '{"private":true}');
  await run(npmCmd, ['install', '--no-audit', '--no-fund', 'ws@^8.18.0'], { cwd: deps, shell: win });
  start('relay', process.execPath, [path.join(repoRoot, 'workers/remote-relay/dev-server.mjs')], {
    env: { ...process.env, PORT: String(ports.relay), NODE_PATH: path.join(deps, 'node_modules') },
  });
  const relayHttp = `http://${LOCAL_HOST}:${ports.relay}`;
  await waitFor('relay', async () => (await fetch(`${relayHttp}/health`)).ok);
  state.relayUrl = `ws://${LOCAL_HOST}:${ports.relay}/relay`;

  // 3. Console built for the local account service, served on localhost.
  const consoleEnv = {
    ...process.env,
    NEXT_PUBLIC_SUPABASE_URL: sb.url,
    NEXT_PUBLIC_SUPABASE_PUBLISHABLE_KEY: sb.anonKey,
    NEXT_TELEMETRY_DISABLED: '1',
    // The console's CSP lets a production build reach these loopback origins. It is fixed when the
    // site is built (web/security-headers.mjs), so a build reused with HARNESS_SKIP_BUILD=1 must be
    // one this harness made with the same ports.
    REMOTE_TEST_CONNECT_SRC: `${sb.url} ws://${LOCAL_HOST}:${ports.relay}`,
  };
  const web = path.join(repoRoot, 'web');
  if (process.env.HARNESS_SKIP_BUILD !== '1') {
    await run(npxCmd, ['next', 'build'], { cwd: web, env: consoleEnv, maxBuffer: 64 << 20, timeout: 900_000, shell: win });
  }
  start('console', npxCmd, ['next', 'start', '-p', String(ports.console), '-H', LOCAL_HOST], { cwd: web, env: consoleEnv, shell: win });
  state.consoleUrl = `http://${LOCAL_HOST}:${ports.console}/console`;
  await waitFor('console', async () => (await fetch(state.consoleUrl)).ok, { tries: 900 });

  // A git remote that answers after SLOW_MS, so a pull from the phone is a slow request that
  // the desktop runs inline (the P1 probe in web/remote-e2e measures what waits behind it).
  const slowMs = Number(process.env.HARNESS_SLOW_MS || 6000);
  const slowGit = http.createServer((request, response) => {
    setTimeout(() => { response.writeHead(404); response.end('slow remote'); }, slowMs);
  });
  await new Promise((resolve) => slowGit.listen(ports.slowGit, LOCAL_HOST, resolve));
  closers.push(() => new Promise((resolve) => { slowGit.closeAllConnections?.(); slowGit.close(resolve); }));
  state.slowMs = slowMs;

  // 4. Real daemon, throwaway home, signed in to the test user, Remote on, fake agent first on PATH.
  const home = path.join(scratch, 'home');
  await mkdir(home, { recursive: true });
  const fake = await installFakeAgent(scratch);
  const git = (...args) => run('git', ['-C', fake.workspace, ...args]);
  await git('remote', 'add', 'origin', `http://${LOCAL_HOST}:${ports.slowGit}/slow.git`);
  await git('config', 'branch.main.remote', 'origin');
  await git('config', 'branch.main.merge', 'refs/heads/main');
  const env = {
    ...process.env,
    PATH: `${fake.bin}${path.delimiter}${process.env.PATH}`,
    NOYCE_HOME: home,
    HOME: home,
    USERPROFILE: home,
    CLAUDE_CONFIG_DIR: path.join(home, 'claude'),
    CODEX_HOME: path.join(home, 'codex'),
    NOYCE_DISABLE_WSL: '1',
    NOYCE_AUTO_UPDATE: '0',
    NOYCE_SUPABASE_URL: sb.url,
    NOYCE_SUPABASE_KEY: sb.anonKey,
    NOYCE_REMOTE_RELAY_URL: state.relayUrl,
    // Notifications for phones go to the site started above, not to the real one.
    NOYCE_PUSH_URL: `http://${LOCAL_HOST}:${ports.console}`,
    NOYCE_TEST_ALLOW_LOOPBACK_HTTP: '1',
    HARNESS_FAKE_LOG: path.join(outDir, 'fake-agent.log'),
  };
  start('daemon', binary(), ['daemon', '--port', String(ports.daemon)], { env });
  const info = await waitFor('daemon.json', async () => JSON.parse(await readFile(path.join(home, 'daemon.json'), 'utf8')), { tries: 300 });
  const daemon = { base: `http://127.0.0.1:${info.port}`, token: info.token, home };
  await waitFor('daemon health', async () => (await fetch(`${daemon.base}/health`, { headers: { Authorization: `Bearer ${daemon.token}` } })).ok);
  await api(daemon, 'PUT', '/api/v1/onboarding/state', { version: 1, step: 'phone', selected: [], picked: false, project: null, skipped: [], finished: true, closed: true, checklistCollapsed: true, dismissed: [], nudgedAt: Date.now() }).catch(() => undefined);
  await api(daemon, 'POST', '/api/v1/auth/session', session);
  await api(daemon, 'POST', '/api/v1/remote/devices', { type: 'enable_account_access', remote_access_confirmed: true });
  // 5. One live chat with a finished turn, so the phone has something to open and continue.
  const launched = await api(daemon, 'POST', '/api/v1/sessions/launch', { agent: 'claude', repo_path: fake.workspace });
  const sessionId = launched.session_id;
  await waitFor('seed prompt', async () => {
    const res = await fetch(`${daemon.base}/api/v1/sessions/${encodeURIComponent(sessionId)}/prompt`, {
      method: 'POST',
      headers: { Authorization: `Bearer ${daemon.token}`, 'Content-Type': 'application/json' },
      body: JSON.stringify({ text: 'Harness seed message' }),
    });
    if (res.status === 409) return false;
    if (!res.ok) throw new Error(`POST /prompt -> ${res.status} ${await res.text()}`);
    return true;
  }, { tries: 50, delay: 300 });
  await api(daemon, 'POST', `/api/v1/sessions/${encodeURIComponent(sessionId)}/remote`, { remote_exposed: true });
  state.seedPrompt = 'Harness seed message';
  state.seedReply = 'Fake reply to: Harness seed message';
  Object.assign(state, { daemon, workspace: fake.workspace, sessionId });
  await writeFile(path.join(outDir, 'state.json'), JSON.stringify(state, null, 2));
  return state;
}

/** Lists the phone requests the desktop is waiting on and approves them (the local API path). */
export async function approvePending(daemon) {
  const view = await api(daemon, 'GET', '/api/v1/remote/devices');
  return view;
}

export { api };

const killGroup = (child, signal) => {
  if (win) {
    if (child.pid) run('taskkill', ['/T', '/F', '/PID', String(child.pid)]).catch(() => undefined);
    return;
  }
  try { process.kill(-child.pid, signal); } catch { /* gone */ }
};

export async function down() {
  for (const close of closers.splice(0)) await close().catch(() => undefined);
  for (const { child } of [...children].reverse()) killGroup(child, 'SIGTERM');
  // Session hosts outlive the daemon by design; everything of ours runs under the scratch folder.
  if (!win && scratch) await run('pkill', ['-f', scratch]).catch(() => undefined);
  await new Promise((resolve) => setTimeout(resolve, 500));
  for (const { child } of children) killGroup(child, 'SIGKILL');
  if (!win && scratch) await run('pkill', ['-9', '-f', scratch]).catch(() => undefined);
  children.length = 0;
  if (supabaseDir) await stopSupabase(supabaseDir);
  supabaseDir = null;
  if (scratch) await rm(scratch, { recursive: true, force: true }).catch(() => undefined);
  scratch = null;
}
