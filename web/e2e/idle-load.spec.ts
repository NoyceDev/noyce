// Noyce stays nearly idle with the console open on a heavy user's history, and light while
// agents work. Reads that walked the whole history once kept a full core busy on a
// three-month-old install (78k limit readings, 86k activity rows, 245k chat messages, 157k
// usage records). This runs the real console, so a new poll or timer anywhere in the app,
// the daemon or the session host is measured too.
import { spawnSync } from 'node:child_process';
import { appendFile, readFile } from 'node:fs/promises';
import { readdirSync, readFileSync, readlinkSync, realpathSync } from 'node:fs';
import path from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { binaryPath, seed, startDaemon } from './daemon';
import { expect, test } from './fixtures';

// CPU time Noyce may use per `MEASURE_MS` in the debug build CI tests (a release build uses a
// fraction). Measured on Linux: 0.6 s with the console open (1.4 s before the whole-history
// totals were kept between changes) and 8 s with a hosted agent printing and two agents
// writing logs (the daemon alone used 12.7 s with the two logs before the chat list indexes).
// CI runners differ: with agents writing, GitHub's Windows runner measured 5.9 s and its Linux
// runner 13.9 s, so that budget stays below one whole core (the fault that started this) with room.
const OPEN_BUDGET_MS = Number(process.env.NOYCE_IDLE_BUDGET_MS || 1_500);
const WRITING_BUDGET_MS = Number(process.env.NOYCE_WRITING_BUDGET_MS || 18_000);
const SETTLE_MS = 20_000;
const MEASURE_MS = 20_000;

const SESSIONS = 1_500;
const ACTIVITY = 90_000;
const QUOTA = 80_000;
const CHAT = 245_000;
const USAGE = 157_000;

const iso = (msAgo: number) => new Date(Date.now() - msAgo).toISOString().replace('Z', '+00:00');
const MINUTE = 60_000;

/** About three months of a heavy user's history, written straight into a migrated database. */
function seedHistory(home: string) {
  const env = { ...process.env, NOYCE_HOME: home, HOME: home, USERPROFILE: home, NOYCE_AUTO_UPDATE: '0', NOYCE_DISABLE_WSL: '1', CLAUDE_CONFIG_DIR: path.join(home, 'claude'), CODEX_HOME: path.join(home, 'codex') };
  const migrated = spawnSync(binaryPath(), ['report'], { env, windowsHide: true, encoding: 'utf8' });
  if (migrated.error) throw migrated.error;
  const db = new DatabaseSync(path.join(home, 'state.db'));
  db.exec('BEGIN');
  db.prepare("INSERT INTO project (id, canonical_key, repo_root, name) VALUES ('heavy', 'heavy', '/workspace/heavy', 'heavy')").run();
  const session = db.prepare("INSERT INTO session (id, agent, surface, project_id, state, started_at, last_event_at) VALUES (?, ?, 'cli', 'heavy', 'idle', ?, ?)");
  for (let i = 0; i < SESSIONS; i++) session.run(`codex:heavy-${i}`, i % 5 === 0 ? 'antigravity' : 'codex', iso(90 * 24 * 60 * MINUTE), iso((i + 60) * MINUTE));
  const activity = db.prepare('INSERT INTO activity_event (session_id, timestamp, kind, tool_name, summary_redacted) VALUES (?, ?, ?, ?, ?)');
  for (let i = 0; i < ACTIVITY; i++) activity.run(`codex:heavy-${i % SESSIONS}`, iso((i + 60) * MINUTE), i % 10_000 === 0 ? 'rate_limited' : 'tool_start', 'Bash', 'ran a command in the project folder');
  const quota = db.prepare("INSERT INTO quota_snapshot (provider, limit_id, window, used_pct, resets_at, basis, observed_at, origin) VALUES ('codex', ?, 'five_hour', ?, ?, 'exact', ?, '')");
  for (let i = QUOTA - 1; i >= 0; i--) quota.run(`limit-${i % 4}`, i % 97, iso(-2 * 60 * MINUTE), iso((Math.floor(i / 4) * 2 + 60) * MINUTE));
  const text = 'A reply of ordinary length that explains a change to the project and what was checked. '.repeat(3);
  const chat = db.prepare('INSERT INTO chat_event (event_id, session_id, turn_index, role, content, created_at) VALUES (?, ?, ?, ?, ?, ?)');
  for (let i = 0; i < CHAT; i++) chat.run(`heavy-chat-${i}`, `codex:heavy-${i % SESSIONS}`, Math.floor(i / SESSIONS), i % 2 ? 'assistant' : 'user', text, iso((i + 60) * MINUTE / 4));
  const usage = db.prepare("INSERT INTO usage_record (dedup_key, session_id, timestamp, model, input_tokens, output_tokens, reasoning_tokens, cache_read_tokens, cache_write_5m_tokens, cache_write_1h_tokens, context_tokens, context_window, cost_usd, cache_savings_usd, cost_basis, pricing_version) VALUES (?, ?, ?, 'gpt-heavy', 1000, 500, 0, 20000, 0, 0, 21500, 400000, 0.05, 0.02, 'estimated', '2026-10-26')");
  for (let i = 0; i < USAGE; i++) usage.run(`heavy-usage-${i}`, `codex:heavy-${i % SESSIONS}`, iso((i + 60) * MINUTE / 2));
  db.exec('COMMIT');
  db.close();
}

/**
 * CPU milliseconds used so far by each process of the Noyce binary under test (the daemon and
 * its session hosts), by process id, on each desktop system.
 */
function noyceCpu(): Map<string, number> {
  const binary = realpathSync(binaryPath());
  const used = new Map<string, number>();
  if (process.platform === 'linux') {
    for (const pid of readdirSync('/proc').filter((name) => /^\d+$/.test(name))) {
      try {
        if (readlinkSync(`/proc/${pid}/exe`) !== binary) continue;
        const fields = readFileSync(`/proc/${pid}/stat`, 'utf8').split(') ')[1].split(' ');
        used.set(pid, (Number(fields[11]) + Number(fields[12])) * 10);
      } catch {
        // The process ended while being read.
      }
    }
  } else if (process.platform === 'win32') {
    const script = `Get-Process | Where-Object { $_.Path -eq '${binary.replace(/'/g, "''")}' } | ForEach-Object { "$($_.Id) $($_.TotalProcessorTime.TotalMilliseconds)" }`;
    const out = spawnSync('powershell.exe', ['-NoProfile', '-Command', script], { encoding: 'utf8', windowsHide: true }).stdout;
    for (const [pid, ms] of out.split(/\r?\n/).filter(Boolean).map((line) => line.trim().split(' '))) used.set(pid, Number(ms));
  } else {
    // macOS `ps` prints minutes:seconds.hundredths.
    const out = spawnSync('ps', ['-axo', 'pid=,time=,comm='], { encoding: 'utf8' }).stdout;
    for (const line of out.split('\n')) {
      const [, pid, minutes, seconds, comm] = line.trim().match(/^(\d+)\s+(\d+):([\d.]+)\s+(.*)$/) ?? [];
      if (comm === binary) used.set(pid, (Number(minutes) * 60 + Number(seconds)) * 1000);
    }
  }
  return used;
}

/** Noyce processes already running before this test (session hosts other specs left). */
let earlier = new Set<string>();

/** CPU milliseconds this test's Noyce processes use over the next `MEASURE_MS`. */
async function cpuOver(): Promise<number> {
  const before = noyceCpu();
  for (const pid of earlier) before.delete(pid);
  expect(before.size, 'the Noyce processes under test are found').toBeGreaterThan(0);
  await new Promise((resolve) => setTimeout(resolve, MEASURE_MS));
  let total = 0;
  for (const [pid, ms] of noyceCpu()) if (!earlier.has(pid)) total += ms - (before.get(pid) ?? 0);
  return Math.round(total);
}

test('the desktop stays nearly idle with the console open on a heavy history, and light while agents work', async ({ browser }) => {
  test.setTimeout(300_000);
  // Its own page: the shared `page` fixture starts a second daemon, which would be measured too.
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
  earlier = new Set(noyceCpu().keys());
  const daemon = await startDaemon({
    seedWith: async (home) => {
      await seed(home, false);
      seedHistory(home);
    },
  });
  try {
    await page.goto(`${daemon.consoleUrl}#/`);
    await expect(page.locator('.app')).toBeVisible();
    const chats = page.getByRole('navigation', { name: 'Projects and chats' }).locator('.chat-row-wrap .chat-row');
    await expect(chats.first()).toBeVisible({ timeout: 30_000 });
    await chats.first().click();
    await expect(page).toHaveURL(/#\/chat\//);

    // Start-up work (migrations, retention, the first history scan) is not idle.
    await page.waitForTimeout(SETTLE_MS);
    const open = await cpuOver();
    console.log(`console open: ${open} ms of CPU in ${MEASURE_MS} ms (budget ${OPEN_BUDGET_MS} ms)`);

    // A terminal agent Noyce hosts keeps printing, with the window on its chat, so the
    // terminal watch and its stream run too.
    const auth = { Authorization: `Bearer ${daemon.token}`, 'Content-Type': 'application/json' };
    const profile = await (await fetch(`${daemon.base}/api/v1/generic-cli/profiles`, {
      method: 'POST',
      headers: auth,
      body: JSON.stringify({ id: '', name: 'Printer', command: process.execPath, args: ['-e', "let i = 0; setInterval(() => console.log('working on step ' + ++i), 200); process.stdin.resume()"], directory: '', env: {}, resume: [], icon: '' }),
    })).json() as { id: string };
    const launched = await fetch(`${daemon.base}/api/v1/sessions/launch`, { method: 'POST', headers: auth, body: JSON.stringify({ agent: 'generic-cli', profile_id: profile.id, repo_path: daemon.home }) });
    expect(launched.ok, await launched.clone().text()).toBe(true);
    const { session_id: hosted } = await launched.json() as { session_id: string };
    await page.goto(`${daemon.consoleUrl}#/chat/${encodeURIComponent(hosted)}`);
    await expect(page.locator('.xterm').first()).toContainText('working on step', { timeout: 20_000 });

    // Two agents keep writing their logs, as running Claude Code and Codex chats do.
    const fixtures = path.resolve(__dirname, '..', '..', 'fixtures');
    const logs = [
      { file: path.join(daemon.home, 'claude', 'projects', '-work-console-demo', '11111111-1111-4111-8111-111111111111.jsonl'), lines: await readFile(path.join(fixtures, 'claude-code', 'v2.1', 'session_sample.jsonl'), 'utf8') },
      { file: path.join(daemon.home, 'codex', 'sessions', '2026', '11', '06', 'rollout-2026-11-06T10-00-00-22222222-2222-4222-8222-222222222222.jsonl'), lines: await readFile(path.join(fixtures, 'codex', 'v0.162', 'rollout_sample.jsonl'), 'utf8') },
    ];
    const writing = setInterval(() => { for (const log of logs) void appendFile(log.file, log.lines.endsWith('\n') ? log.lines : `${log.lines}\n`); }, 1_000);
    let busy: number;
    try {
      busy = await cpuOver();
    } finally {
      clearInterval(writing);
    }
    console.log(`agents writing: ${busy} ms of CPU in ${MEASURE_MS} ms (budget ${WRITING_BUDGET_MS} ms)`);
    await fetch(`${daemon.base}/api/v1/sessions/${encodeURIComponent(hosted)}/stop`, { method: 'POST', headers: auth }).catch(() => undefined);

    expect(open, `the daemon used ${open} ms of CPU in ${MEASURE_MS} ms with only the console open`).toBeLessThanOrEqual(OPEN_BUDGET_MS);
    expect(busy, `the daemon used ${busy} ms of CPU in ${MEASURE_MS} ms while two agents wrote`).toBeLessThanOrEqual(WRITING_BUDGET_MS);
  } finally {
    await daemon.stop();
  }
});
