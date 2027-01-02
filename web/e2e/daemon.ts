import { type ChildProcess, spawn } from 'node:child_process';
import { chmod, cp, mkdir, mkdtemp, readdir, readFile, rm, writeFile } from 'node:fs/promises';
import { createServer } from 'node:net';
import { tmpdir } from 'node:os';
import path from 'node:path';

const repoRoot = path.resolve(__dirname, '..', '..');

export interface Daemon {
  /** `http://127.0.0.1:<port>` of the daemon under test. */
  base: string;
  /** Bearer token the console receives through its launch URL. */
  token: string;
  /** Console URL with the token, as the tray and desktop shell open it. */
  consoleUrl: string;
  home: string;
  stop(): Promise<void>;
}

export function binaryPath(): string {
  if (process.env.NOYCE_BINARY) return path.resolve(process.env.NOYCE_BINARY);
  const target = process.env.CARGO_TARGET_DIR ?? path.join(repoRoot, 'target');
  return path.join(target, 'debug', process.platform === 'win32' ? 'noyce.exe' : 'noyce');
}

// Ports fetch refuses to connect to ("bad port"); the OS can hand one out as a free port.
const FETCH_BLOCKED = new Set([1719, 1720, 1723, 2049, 3659, 4045, 4190, 5060, 5061, 6000, 6566, 6665, 6666, 6667, 6668, 6669, 6679, 6697, 10080]);

async function freePort(): Promise<number> {
  for (;;) {
    const probe = createServer();
    await new Promise<void>((resolve) => probe.listen(0, '127.0.0.1', resolve));
    const { port } = probe.address() as { port: number };
    await new Promise((resolve) => probe.close(resolve));
    if (port >= 1024 && !FETCH_BLOCKED.has(port)) return port;
  }
}

/** Copies anonymized agent logs from `fixtures/` into the temp agent homes the daemon scans. */
export async function seed(home: string, desktopClaude: boolean): Promise<void> {
  const fixtures = path.join(repoRoot, 'fixtures');
  const claudeProject = path.join(home, 'claude', 'projects', '-work-console-demo');
  await mkdir(claudeProject, { recursive: true });
  await cp(
    path.join(fixtures, 'claude-code', 'v2.1', 'session_sample.jsonl'),
    path.join(claudeProject, '11111111-1111-4111-8111-111111111111.jsonl'),
  );
  if (desktopClaude) {
    await cp(
      path.join(fixtures, 'claude-code', 'v2.1.321', 'desktop-main.jsonl'),
      path.join(claudeProject, '33333333-3333-4333-8333-333333333333.jsonl'),
    );
  }
  const codexDay = path.join(home, 'codex', 'sessions', '2026', '11', '06');
  await mkdir(codexDay, { recursive: true });
  await cp(
    path.join(fixtures, 'codex', 'v0.162', 'rollout_sample.jsonl'),
    path.join(codexDay, 'rollout-2026-11-06T10-00-00-22222222-2222-4222-8222-222222222222.jsonl'),
  );
}

/** Starts the real daemon on a free loopback port with an isolated `NOYCE_HOME` and fixture data. */
export async function startDaemon(options: {
  seed?: boolean;
  desktopClaude?: boolean;
  seedWith?: (home: string) => Promise<void>;
  /**
   * First-run setup: 'done' (default) saves it as finished with every Home checklist item set
   * aside, so neither setup nor the checklist shows over other screens; 'fresh' saves nothing, like a new install; an object is saved as the setup state.
   */
  setup?: 'done' | 'fresh' | Record<string, unknown>;
  /** Run with a PATH holding no programs, so no agent CLI is found. */
  noAgents?: boolean;
  /** With `noAgents`: stand-in CLIs on that PATH (`codex`, `aider`), each printing a version and exiting. */
  standIns?: string[];
  /** Leave a `~/.gnomcode` folder behind, as carried-over Gnomcode data does. */
  gnomcodeHome?: boolean;
  /** A scratch folder put first on PATH, for stand-in agent CLIs. */
  binFirst?: string;
  /** Extra environment variables passed to the test daemon. */
  env?: Record<string, string>;
} = {}): Promise<Daemon> {
  const home = await mkdtemp(path.join(tmpdir(), 'noyce-e2e-'));
  if (options.seedWith) await options.seedWith(home);
  else if (options.seed !== false) await seed(home, options.desktopClaude === true);
  if (options.gnomcodeHome) await mkdir(path.join(home, '.gnomcode', 'worktrees', 'shop-1'), { recursive: true });
  const emptyBin = options.noAgents ? await mkdtemp(path.join(tmpdir(), 'noyce-e2e-bin-')) : null;
  for (const name of emptyBin ? options.standIns ?? [] : []) {
    const file = path.join(emptyBin!, process.platform === 'win32' ? `${name}.cmd` : name);
    await writeFile(file, process.platform === 'win32' ? '@echo 1.0.0\r\n' : '#!/bin/sh\necho 1.0.0\n');
    await chmod(file, 0o755);
  }
  // On Windows the daemon also finds agents and their settings under AppData and Program Files, so a test
  // daemon gets its own: it never reads or writes this machine's, and "no agents" really finds none.
  const windowsDirs: Record<string, string> = {};
  if (process.platform === 'win32') {
    windowsDirs.APPDATA = path.join(home, 'AppData', 'Roaming');
    windowsDirs.LOCALAPPDATA = path.join(home, 'AppData', 'Local');
    if (emptyBin) for (const key of ['ProgramFiles', 'ProgramFiles(x86)', 'ProgramW6432']) windowsDirs[key] = emptyBin;
    await Promise.all([windowsDirs.APPDATA, windowsDirs.LOCALAPPDATA].map((dir) => mkdir(dir, { recursive: true })));
  }
  const replaced = new Set([...(emptyBin ? ['path'] : []), ...Object.keys(windowsDirs).map((key) => key.toLowerCase())]);
  // Windows treats variable names without regard to case: drop the inherited spelling before setting ours.
  const inherited = Object.fromEntries(Object.entries(process.env).filter(([key]) => !replaced.has(key.toLowerCase())));
  const env: NodeJS.ProcessEnv = {
    ...(inherited as NodeJS.ProcessEnv),
    ...windowsDirs,
    ...(emptyBin ? { PATH: process.platform === 'win32' ? `${emptyBin};${path.join(process.env.SystemRoot || 'C:\\Windows', 'System32')}` : emptyBin } : {}),
    ...(options.binFirst ? { PATH: `${options.binFirst}${path.delimiter}${emptyBin ?? process.env.PATH ?? ''}` } : {}),
    NOYCE_HOME: home,
    HOME: home,
    USERPROFILE: home,
    CLAUDE_CONFIG_DIR: path.join(home, 'claude'),
    CODEX_HOME: path.join(home, 'codex'),
    // Never read this machine's WSL distros (ADR 0060); tests mock the picker.
    NOYCE_DISABLE_WSL: '1',
    // No spec is a visit to the website: no update check and no price list download (no-website.spec.ts).
    NOYCE_AUTO_UPDATE: '0',
    ...(options.env ?? {}),
  };
  const port = await freePort();
  const child: ChildProcess = spawn(binaryPath(), ['daemon', '--port', String(port)], {
    env,
    windowsHide: true,
    stdio: ['ignore', 'pipe', 'pipe'],
  });
  let log = '';
  child.stdout?.on('data', (chunk) => (log += chunk));
  child.stderr?.on('data', (chunk) => (log += chunk));

  let info: { port: number; token: string } | undefined;
  for (let attempt = 0; attempt < 200 && !info; attempt++) {
    try {
      info = JSON.parse(await readFile(path.join(home, 'daemon.json'), 'utf8'));
    } catch {
      await new Promise((resolve) => setTimeout(resolve, 100));
    }
  }
  if (!info) {
    child.kill();
    throw new Error(`daemon did not publish daemon.json:\n${log}`);
  }
  const base = `http://127.0.0.1:${info.port}`;
  for (let attempt = 0; attempt < 200; attempt++) {
    try {
      const response = await fetch(`${base}/health`, { headers: { Authorization: `Bearer ${info.token}` } });
      if (response.ok) break;
    } catch {
      /* not listening yet */
    }
    await new Promise((resolve) => setTimeout(resolve, 100));
  }

  const setup = options.setup ?? 'done';
  if (setup !== 'fresh') {
    const state = setup === 'done'
      ? { version: 1, step: 'phone', selected: [], picked: false, project: null, skipped: [], finished: true, closed: true, checklistCollapsed: true, dismissed: ['agents', 'project', 'notifications', 'phone', 'agent:claude', 'agent:codex', 'agent:antigravity', 'agent:opencode'], nudgedAt: Date.now() }
      : setup;
    const saved = await fetch(`${base}/api/v1/onboarding/state`, { method: 'PUT', headers: { Authorization: `Bearer ${info.token}`, 'Content-Type': 'application/json' }, body: JSON.stringify(state) });
    if (!saved.ok) throw new Error(`could not save the setup state: ${saved.status}`);
  }

  return {
    base,
    token: info.token,
    consoleUrl: `${base}/?token=${info.token}`,
    home,
    async stop() {
      child.kill();
      await new Promise((resolve) => setTimeout(resolve, 300));
      // Terminals outlive the service on purpose, so the ones of this home are ended by hand.
      const sessions = path.join(home, 'sessions');
      for (const name of await readdir(sessions).catch(() => [])) {
        try {
          const { host_pid: pid } = JSON.parse(await readFile(path.join(sessions, name), 'utf8')) as { host_pid: number };
          if (pid > 1) process.kill(pid);
        } catch {
          /* it ended already, or the file is no record */
        }
      }
      await rm(home, { recursive: true, force: true }).catch(() => undefined);
      if (emptyBin) await rm(emptyBin, { recursive: true, force: true }).catch(() => undefined);
    },
  };
}
