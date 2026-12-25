// The reply shows while the agent writes it, and the finished message from the agent's log takes
// its place: no double, no jump, and nobody who scrolled up is moved.
import { appendFile, mkdir, rm, writeFile } from 'node:fs/promises';
import path from 'node:path';
import type { Page } from '@playwright/test';
import { type Daemon, startDaemon } from './daemon';
import { AxeBuilder, expect, setTheme, test } from './fixtures';
import { launch, standIns } from './growing-agents';
import { countRedraws } from './redraws';

const ID = '88888888-8888-4888-8888-888888888888';
const FIRST = 'The build has three steps.';
const WHOLE = `${FIRST} The first one reads the settings.\n\n- **Compile** takes the longest.\n- Sign needs the key.`;

test.describe('in a chat', () => {
  let daemon: Daemon;
  let log = '';
  let turns = 0;
  const shared = { cwd: '/work/growing-demo', sessionId: ID, version: '2.1.358', entrypoint: 'cli', isSidechain: false };
  const said = (n: number, text: string, at = Date.now()) => `${JSON.stringify({ ...shared, parentUuid: `u${n}`, type: 'assistant', uuid: `a${n}`, requestId: `r${n}`, timestamp: new Date(at).toISOString(), message: { model: 'claude-opus-5', id: `m${n}`, type: 'message', role: 'assistant', stop_reason: 'end_turn', content: [{ type: 'text', text }] } })}\n`;
  const asked = (n: number, text: string, at = Date.now()) => `${JSON.stringify({ ...shared, parentUuid: n ? `a${n - 1}` : null, type: 'user', uuid: `u${n}`, timestamp: new Date(at).toISOString(), message: { role: 'user', content: text } })}\n`;

  test.beforeAll(async () => {
    daemon = await startDaemon({ seedWith: async (home) => {
      const dir = path.join(home, 'claude', 'projects', '-work-growing-demo');
      await mkdir(dir, { recursive: true });
      log = path.join(dir, `${ID}.jsonl`);
      let rows = '';
      for (turns = 0; turns < 250; turns++) {
        const at = Date.now() - (3600 - turns * 10) * 1000;
        rows += asked(turns, `Question ${turns}`, at) + said(turns, `Answer ${turns}, with a few words more so that it fills a line or two of the chat.`, at + 2000);
      }
      await writeFile(log, rows);
    } });
  });
  test.afterAll(async () => { await daemon?.stop(); });

  interface Agent { text: string; at: number; asked: number[]; stored: boolean }

  /** Opens the chat as one Noyce runs whose agent works. `write` is what the agent has written so far. */
  async function open(page: Page): Promise<{ agent: Agent; write: (text: string) => void; finish: (text: string) => Promise<void> }> {
    const agent: Agent = { text: '', at: 0, asked: [], stored: false };
    let last: string | null = null;
    await page.route(/\/api\/v1\/sessions(\?.*)?$/, async (route) => {
      const response = await route.fetch();
      const body = await response.json();
      for (const it of (Array.isArray(body) ? body : body.sessions) || []) Object.assign(it, { managed: true, status: 'working', live: { ...it.live, state: 'working' } });
      await route.fulfill({ response, json: body });
    });
    await page.route('**/api/v1/command', async (route) => {
      const request = route.request().postDataJSON();
      if (request.type === 'setup') return route.fulfill({ json: { type: 'setup', blocker: null, busy: true, hosted: true, agent: 'Claude Code', capabilities: {} } });
      if (request.type !== 'message_being_written') return route.fallback();
      agent.asked.push(Date.now());
      for (let n = 0; n < 15 && request.after === agent.at; n++) await new Promise((resolve) => setTimeout(resolve, 50));
      return route.fulfill({ json: { type: 'writing', session_id: request.session_id, hosted: true, at: agent.at, text: request.after === agent.at && agent.at ? null : agent.text, stored: agent.stored, last } }).catch(() => undefined);
    });
    await page.goto(`${daemon.consoleUrl}#/chat/${encodeURIComponent(`claude-code:${ID}`)}`);
    await expect(page.locator('.chat-column').getByText(`Question ${turns - 1}`, { exact: true })).toBeVisible({ timeout: 30_000 });
    last = await page.locator('.reply[data-event-id]').last().getAttribute('data-event-id');
    return {
      agent,
      write: (text) => { agent.text = text; agent.at += 1; agent.stored = false; },
      finish: async (text) => { await appendFile(log, asked(turns, `Question ${turns}`) + said(turns, text)); turns += 1; agent.stored = true; },
    };
  }
  const growing = (page: Page) => page.locator('.reply.growing');

  test('it grows, and the finished reply takes its place without a double or a jump', async ({ page }) => {
    const { write, finish } = await open(page);
    await expect(growing(page)).toHaveCount(0);
    write(FIRST);
    await expect(growing(page)).toHaveText(new RegExp(FIRST));
    write(WHOLE);
    await expect(growing(page).locator('li')).toHaveCount(2);
    await expect(growing(page).locator('strong')).toHaveText('Compile');
    // From here every drawing is looked at: the text is there exactly once, and never fades in again.
    await page.evaluate((first) => {
      const seen = { counts: new Set<number>(), faint: 0 };
      (window as unknown as { seen: typeof seen }).seen = seen;
      const look = () => {
        const all = [...document.querySelectorAll('.chat-column .reply')].filter((it) => it.textContent?.includes(first));
        seen.counts.add(all.length);
        if (all.some((it) => getComputedStyle(it).opacity !== '1')) seen.faint += 1;
        requestAnimationFrame(look);
      };
      look();
    }, FIRST);
    const height = (await growing(page).boundingBox())!.height;
    await finish(WHOLE);
    await expect(growing(page)).toHaveCount(0, { timeout: 15_000 });
    const done = page.locator('.reply', { hasText: FIRST });
    await expect(done).toHaveCount(1);
    expect(Math.abs((await done.boundingBox())!.height - height)).toBeLessThan(2);
    await page.waitForTimeout(500);
    const seen = await page.evaluate(() => { const it = (window as unknown as { seen: { counts: Set<number>; faint: number } }).seen; return { counts: [...it.counts], faint: it.faint }; });
    expect(seen).toEqual({ counts: [1], faint: 0 });
  });

  test('a reader who scrolled up stays there, and Latest goes to the growing reply', async ({ page }) => {
    const { write } = await open(page);
    write(FIRST);
    await expect(growing(page)).toBeInViewport();
    // At the end the chat follows the reply.
    write(`${WHOLE}\n\n${'Another sentence of the same reply. '.repeat(40)}`);
    await expect(growing(page)).toContainText('Another sentence');
    const scroller = page.locator('.chat-scroll');
    await expect.poll(() => scroller.evaluate((el) => el.scrollHeight - el.scrollTop - el.clientHeight)).toBeLessThan(3);
    await scroller.evaluate((el) => { el.scrollTop -= 1500; });
    const latest = page.getByRole('button', { name: 'Go to the latest message' });
    await expect(latest).toBeVisible();
    const before = await scroller.evaluate((el) => el.scrollTop);
    write(`${WHOLE}\n\n${'Another sentence of the same reply. '.repeat(80)}The end.`);
    await expect(growing(page)).toContainText('The end.');
    expect(await scroller.evaluate((el) => el.scrollTop)).toBe(before);
    await latest.click();
    await expect.poll(() => scroller.evaluate((el) => el.scrollHeight - el.scrollTop - el.clientHeight)).toBeLessThan(3);
  });

  test('text being selected is not taken away', async ({ page }) => {
    const { write } = await open(page);
    write(FIRST);
    await expect(growing(page)).toBeVisible();
    await growing(page).locator('p').first().selectText();
    write(WHOLE);
    await page.waitForTimeout(1200);
    await expect(growing(page).locator('li')).toHaveCount(0);
    expect(await page.evaluate(() => getSelection()?.toString().trim())).toBe(FIRST);
    await page.evaluate(() => getSelection()?.removeAllRanges());
    write(`${WHOLE}\n- Then it is done.`);
    await expect(growing(page).locator('li')).toHaveCount(3);
  });

  test('a window nobody sees asks for nothing', async ({ page }) => {
    const { agent, write } = await open(page);
    write(FIRST);
    await expect(growing(page)).toBeVisible();
    await page.evaluate(() => Object.defineProperty(document, 'hidden', { configurable: true, get: () => true }));
    await page.waitForTimeout(1200);
    const before = agent.asked.length;
    write(WHOLE);
    await page.waitForTimeout(2500);
    expect(agent.asked.length).toBe(before);
    await page.evaluate(() => Object.defineProperty(document, 'hidden', { configurable: true, get: () => false }));
    await expect(growing(page).locator('li')).toHaveCount(2);
  });

  test('a long chat is not drawn again when the reply grows', async ({ page }) => {
    const redraws = await countRedraws(page);
    const { write } = await open(page);
    write(FIRST);
    await expect(growing(page)).toBeVisible();
    const drawn = await page.locator('.chat-column .reply').count();
    expect(drawn).toBeGreaterThan(20);
    await page.waitForTimeout(500);
    await redraws.reset();
    for (let n = 1; n <= 10; n++) {
      write(`${FIRST} ${'And one more sentence. '.repeat(n)}`);
      await page.waitForTimeout(150);
    }
    await expect(growing(page)).toContainText('And one more sentence.');
    const { transcript } = await redraws.since();
    // The growing reply only (a handful of elements each time), none of the finished ones.
    expect(transcript.elements).toBeLessThan(drawn * 4);
  });

  for (const width of [320, 390]) {
    test.describe(`on a phone of ${width} px`, () => {
      test.use({ viewport: { width, height: 700 }, hasTouch: true, isMobile: true });
      test('it fits and passes axe in both themes', async ({ page }) => {
        const { write } = await open(page);
        write(`${WHOLE}\n\n\`\`\`\nlet a_very_long_line_of_code = "that does not fit on a phone at all, however it is turned";\n\`\`\``);
        await expect(growing(page).locator('pre')).toBeVisible();
        expect(await page.evaluate(() => document.documentElement.scrollWidth - innerWidth)).toBeLessThanOrEqual(0);
        const box = (await growing(page).boundingBox())!;
        expect(box.x + box.width).toBeLessThanOrEqual(width);
        for (const theme of ['light', 'dark']) {
          await setTheme(page, theme);
          const { violations } = await new AxeBuilder({ page }).include('.reply.growing').analyze();
          expect(violations.flatMap((v) => v.nodes.map((n) => `${v.id}: ${n.html}`)), theme).toEqual([]);
        }
      });
    });
  }
});

test.describe('from the agent to the chat', () => {
  test.skip(process.platform === 'win32', 'the stand-in CLIs are scripts');
  for (const [agent, first, more] of [
    ['claude', 'Sunlight contains every color', 'Rayleigh scattering'],
    ['codex', 'Here is how the build works, step by step.', 'Before you start'],
  ]) {
    test(`${agent} is heard by the service itself`, async ({ page }) => {
      test.setTimeout(90_000);
      const bin = await standIns();
      const daemon = await startDaemon({ binFirst: bin });
      try {
        const id = await launch(daemon, agent);
        await page.goto(`${daemon.consoleUrl}#/chat/${encodeURIComponent(id)}`);
        const reply = page.locator('.reply.growing');
        await expect(reply).toContainText(first, { timeout: 30_000 });
        await expect(reply).toContainText(more, { timeout: 30_000 });
        await expect(reply).toHaveCount(1);
      } finally {
        await page.unrouteAll({ behavior: 'ignoreErrors' });
        await daemon.stop();
        await rm(bin, { recursive: true, force: true });
      }
    });
  }
});
