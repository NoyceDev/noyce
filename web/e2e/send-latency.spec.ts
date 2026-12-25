// How fast a phone sees a chat move: (a) from pressing Send until your own message shows, and
// (b) from the agent writing its first output until it shows. Runs a real throwaway daemon with a
// phone-sized, touch, mobile browser and Chrome's network throttling. The agent is scripted: the
// test appends a line to the chat's log the way a running agent does, and no prompt reaches any
// agent (the send is answered by the test after a relay-like delay).
//
// Limit: this measures the local daemon over throttled HTTP, not the encrypted relay. The relay
// adds its own hop to every request and notice, so real phone numbers are higher by about one
// relay round trip; the shape (what waits on what) is the same.
//
// Set NOYCE_LATENCY_REPORT=1 to print the numbers of several rounds per profile.
import { appendFile, copyFile, mkdir, readFile } from 'node:fs/promises';
import path from 'node:path';
import { type Browser, type Page, devices } from '@playwright/test';
import { startDaemon, type Daemon } from './daemon';
import { expect, test } from './fixtures';
// Tests here use the new chat's message box, which shows only with an agent installed (fixtures.ts).
test.use({ claudeInstalled: true });

interface Profile { name: string; latency: number; kbps: number }
const SLOW_4G: Profile = { name: 'Slow 4G', latency: 400, kbps: 400 };
const WIFI: Profile = { name: 'Wi-Fi', latency: 20, kbps: 30_000 };

const LOG = path.join('claude', 'projects', '-work-console-demo', '11111111-1111-4111-8111-111111111111.jsonl');

async function useFreshBundle(page: Page) {
  const bundle = process.env.NOYCE_E2E_APP_UI;
  if (!bundle) return;
  const body = await readFile(bundle);
  await page.route(/\/app\/app\.js$/, (route) => route.fulfill({ body, contentType: 'text/javascript; charset=utf-8' }));
}

async function phone(browser: Browser, daemon: Daemon, profile: Profile): Promise<Page> {
  const { defaultBrowserType: _ignored, ...pixel } = devices['Pixel 7'];
  const page = await (await browser.newContext(pixel)).newPage();
  await useFreshBundle(page);
  const cdp = await page.context().newCDPSession(page);
  await cdp.send('Network.enable');
  const bytes = (profile.kbps * 1024) / 8;
  await cdp.send('Network.emulateNetworkConditions', { offline: false, latency: profile.latency, downloadThroughput: bytes, uploadThroughput: bytes });
  // The send is acknowledged after one relay round trip and the host's delivery, as on a phone.
  await page.route('**/api/v1/sessions/*/prompt', async (route) => {
    await new Promise((resolve) => setTimeout(resolve, profile.latency * 2 + 300));
    await route.fulfill({ json: { ok: true, status: 'sent' } }).catch(() => undefined);
  });
  // The fixture chat is treated as one Noyce runs, so it has a reply box.
  await page.route(/\/api\/v1\/sessions(\?.*)?$/, async (route) => {
    const response = await route.fetch();
    const body = await response.json();
    for (const s of body.sessions || []) s.managed = true;
    return route.fulfill({ response, json: body });
  });
  // The daemon indexes the seeded log after it starts listening, and a long log takes longer on a
  // slow runner, so wait for the chat to be listed instead of reading the list once.
  let list: { id: string; title?: string }[] = [];
  await expect.poll(async () => {
    const sessions = await (await fetch(`${daemon.base}/api/v1/sessions`, { headers: { Authorization: `Bearer ${daemon.token}` } })).json() as { sessions?: { id: string; title?: string }[] } | { id: string }[];
    list = Array.isArray(sessions) ? sessions : sessions.sessions || [];
    return list.length;
  }, { timeout: 60_000 }).toBeGreaterThan(0);
  const chat = list.find((s) => /claude/i.test(JSON.stringify(s))) || list[0];
  if (process.env.NOYCE_LATENCY_REPORT) {
    page.on('requestfinished', async (request) => {
      if (!/\/chat\?/.test(request.url())) return;
      const size = (await request.sizes().catch(() => null))?.responseBodySize;
      console.log(`[latency] chat fetch ${new URL(request.url()).search} ${size} bytes in ${Math.round(request.timing().responseEnd)} ms`);
    });
    page.on('requestfailed', (request) => console.log(`[latency] failed ${request.url().slice(-60)} ${request.failure()?.errorText}`));
  }
  await page.goto(`${daemon.consoleUrl}#/chat/${encodeURIComponent(chat.id)}`);
  await expect(page.getByPlaceholder(/^Reply/)).toBeVisible({ timeout: 30_000 });
  // The conversation is on screen (on a slow link a long chat takes seconds to arrive).
  await expect(page.locator('.empty-state, [data-event-id]').first()).toBeVisible({ timeout: 60_000 });
  // Let the first loads and the notice stream settle before timing anything.
  await page.waitForTimeout(3000);
  return page;
}

/** Starts watching for `text` in the page; resolves to the wall-clock time it first showed. */
async function watch(page: Page, text: string): Promise<() => Promise<number>> {
  await page.evaluate((marker) => {
    const w = window as unknown as Record<string, number>;
    delete w[`seen:${marker}`];
    // Checked on every change to the page, so the time is when the text was put on screen.
    const observer = new MutationObserver(() => {
      // Any text on the page except what is still typed in the box.
      const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
      let found = false;
      for (let node = walker.nextNode(); node && !found; node = walker.nextNode()) {
        found = node.parentElement?.tagName !== 'TEXTAREA' && (node.textContent || '').includes(marker);
      }
      if (!found) return;
      w[`seen:${marker}`] = Date.now();
      observer.disconnect();
    });
    observer.observe(document.body, { childList: true, subtree: true, characterData: true });
  }, text);
  return async () => {
    await page.waitForFunction((marker) => (window as unknown as Record<string, number>)[`seen:${marker}`] !== undefined, text, { timeout: 20_000, polling: 50 })
      .catch(() => { throw new Error(`"${text}" did not show within 20 s`); });
    return page.evaluate((marker) => (window as unknown as Record<string, number>)[`seen:${marker}`], text);
  };
}

async function round(page: Page, daemon: Daemon, n: number): Promise<{ own: number; reply: number }> {
  const said = `latency check ${n} ${Date.now().toString(36)}`;
  const box = page.getByPlaceholder(/^Reply/);
  await box.fill(said);
  const ownSeen = await watch(page, said);
  const sentAt = await page.evaluate(() => Date.now());
  await box.press('Enter');
  const own = (await ownSeen()) - sentAt;

  // The agent's first output, written to its log as a running agent does.
  const answer = `scripted reply ${n} ${Date.now().toString(36)}`;
  const replySeen = await watch(page, answer);
  const line = {
    parentUuid: null, isSidechain: false, type: 'assistant', uuid: `lat-${n}-${Date.now()}`,
    timestamp: new Date().toISOString(), sessionId: 'id_0002', cwd: '/workspace/sample-project',
    message: { model: 'claude-opus-5', id: `msg-lat-${n}`, type: 'message', role: 'assistant', content: [{ type: 'text', text: answer }], stop_reason: 'end_turn' },
  };
  const wroteAt = await page.evaluate(() => Date.now());
  await appendFile(path.join(daemon.home, LOG), `${JSON.stringify(line)}\n`);
  const reply = (await replySeen()) - wroteAt;
  // Let the turn settle so the next round starts from a quiet chat.
  await page.waitForTimeout(1500);
  return { own, reply };
}

/** A chat with a long history: 300 turns of about 1 KB each, so a full page is large. */
async function longChat(home: string): Promise<void> {
  const file = path.join(home, LOG);
  await mkdir(path.dirname(file), { recursive: true });
  await copyFile(path.join(__dirname, '..', '..', 'fixtures', 'claude-code', 'v2.1', 'session_sample.jsonl'), file);
  const filler = 'The build passed and the change is ready for review. '.repeat(18);
  const lines: string[] = [];
  for (let n = 0; n < 300; n++) {
    const at = new Date(Date.parse('2026-09-02T14:00:00Z') + n * 1000).toISOString();
    const role = n % 2 ? 'assistant' : 'user';
    const content = [{ type: 'text', text: `${role} turn ${n}. ${filler}` }];
    lines.push(JSON.stringify(role === 'user'
      ? { parentUuid: null, isSidechain: false, type: 'user', uuid: `long-${n}`, timestamp: at, sessionId: 'id_0002', cwd: '/workspace/sample-project', message: { role: 'user', content } }
      : { parentUuid: null, isSidechain: false, type: 'assistant', uuid: `long-${n}`, timestamp: at, sessionId: 'id_0002', cwd: '/workspace/sample-project', message: { model: 'claude-opus-5', id: `msg-long-${n}`, type: 'message', role: 'assistant', content, stop_reason: 'end_turn' } }));
  }
  await appendFile(file, `${lines.join('\n')}\n`);
}

const median = (values: number[]) => [...values].sort((a, b) => a - b)[Math.floor(values.length / 2)];

for (const [profile, long] of [[SLOW_4G, false], [WIFI, false], [SLOW_4G, true], [WIFI, true]] as const) {
  test(`on ${profile.name}${long ? ' in a long chat' : ''}, your message shows at once and the reply soon after`, async ({ browser }) => {
    test.setTimeout(240_000);
    const daemon = await startDaemon({ noAgents: true, ...(long ? { seedWith: longChat } : {}) });
    try {
      const page = await phone(browser, daemon, profile);
      const rounds = process.env.NOYCE_LATENCY_REPORT ? 5 : 3;
      const results: { own: number; reply: number }[] = [];
      for (let n = 0; n < rounds; n++) results.push(await round(page, daemon, n));
      const own = median(results.map((r) => r.own));
      const reply = median(results.map((r) => r.reply));
      if (process.env.NOYCE_LATENCY_REPORT) {
        console.log(`[latency] ${profile.name}${long ? ' long chat' : ''}: own ${results.map((r) => r.own).join(', ')} ms (median ${own}); reply ${results.map((r) => r.reply).join(', ')} ms (median ${reply})`);
      }
      // Your own message never waits on the network.
      for (const r of results) expect(r.own).toBeLessThan(300);
      // The reply arrives on the desktop's notice: one notice plus one small fetch, not a poll.
      expect(reply).toBeLessThan(profile === SLOW_4G ? 2500 : 1000);
      await page.context().close();
    } finally {
      await daemon.stop();
    }
  });
}
