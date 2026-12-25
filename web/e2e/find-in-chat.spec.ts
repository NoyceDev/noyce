import { appendFile, mkdir, readFile, writeFile } from 'node:fs/promises';
import path from 'node:path';
import { test as plain, type Page } from '@playwright/test';
import { componentFixture } from './component-fixture';
import { startDaemon, type Daemon } from './daemon';
import { AxeBuilder, test as base, expect } from './fixtures';

// A made-up long chat: the first message, a folded step, a code block, a table and a cut-off
// message hold words that are looked for; 150 replies in the middle share one word.
const LONG = 'f1000000-0000-4000-8000-000000000001';
const SHORT = 'f2000000-0000-4000-8000-000000000002';
const TURNS = 450;
const log = (home: string, id: string) => path.join(home, 'claude', 'projects', '-work-quarry', `${id}.jsonl`);

function lines(id: string, start: number, turns: { user: string; reply: string; step?: string }[]): string {
  let at = start;
  let parent: string | null = null;
  const out: string[] = [];
  const add = (uuid: string, type: string, message: object) => {
    out.push(JSON.stringify({ parentUuid: parent, isSidechain: false, type, message, uuid, timestamp: new Date(at).toISOString(), entrypoint: 'cli', cwd: '/work/quarry', sessionId: id, version: '2.1.325', gitBranch: 'main' }));
    parent = uuid;
    at += 1000;
  };
  const says = (uuid: string, content: object) => add(uuid, 'assistant', { model: 'claude-opus-5', id: `msg-${uuid}`, type: 'message', role: 'assistant', content: [content], stop_reason: 'end_turn', usage: { input_tokens: 10, output_tokens: 10 } });
  turns.forEach(({ user, reply, step }, i) => {
    add(`${id}-u${i}`, 'user', { role: 'user', content: [{ type: 'text', text: user }] });
    if (step) says(`${id}-t${i}`, { type: 'tool_use', id: `toolu_${i}`, name: 'Bash', input: { command: step } });
    says(`${id}-a${i}`, { type: 'text', text: reply });
  });
  return `${out.join('\n')}\n`;
}

async function seed(home: string): Promise<void> {
  await mkdir(path.dirname(log(home, LONG)), { recursive: true });
  const turns = Array.from({ length: TURNS }, (_, i) => ({
    user: i === 0 ? 'Where does the granite_cart() call come from?' : `Question ${i} about the quarry.`,
    reply: i >= 100 && i < 250 ? `Answer ${i}: the **limestone** crusher runs.` : `Answer ${i} with nothing special.`,
    step: i === 20 ? 'npm run dust-check -- --filter "belt (north)"' : undefined,
  }));
  turns[30].reply = `The loader:\n\n\`\`\`ts\n${Array.from({ length: 6 }, (_, i) => `const step${i} = ${i};`).join('\n')}\nconst far = "${'-'.repeat(260)}basalt_marker";\n\`\`\`\n\n| Stone | Count |\n| --- | --- |\n| marble\\|slab | 12 |`;
  turns[40].user = `${Array.from({ length: 30 }, (_, i) => `Line ${i} of a long note.`).join('\n')}\nThe last line names obsidian.`;
  await writeFile(log(home, LONG), lines(LONG, Date.now() - 3 * 3600_000, turns));
  await writeFile(log(home, SHORT), lines(SHORT, Date.now() - 26 * 3600_000, [{ user: 'Tidy the shed.', reply: 'The shed is tidy; the limestone went out.' }]));
}

const test = base.extend<object, { daemon: Daemon }>({
  daemon: [async ({}, use) => {
    const daemon = await startDaemon({ seedWith: seed });
    await use(daemon);
    await daemon.stop();
  }, { scope: 'worker' }],
});

test.beforeEach(async ({ page }) => {
  await page.route('**/app/app.js', (route) => route.fulfill({ path: path.resolve(__dirname, '../../crates/daemon/src/app-ui.js'), contentType: 'text/javascript' }));
  await page.route('**/app/app.css', (route) => route.fulfill({ path: path.resolve(__dirname, '../app-ui/app.css'), contentType: 'text/css' }));
});

const bar = (page: Page) => page.getByRole('search', { name: 'Find in this chat' });
const words = (page: Page) => page.getByRole('textbox', { name: 'Find in this chat' });
const count = (page: Page) => bar(page).getByRole('status').first();
const drawn = (page: Page) => page.locator('.chat-column [data-event-id]').count();

/** The words marked as the current hit, and whether they can be seen in every box around them. */
const current = (page: Page) => page.evaluate(() => {
  const range = [...(CSS.highlights.get('find-now') ?? [])][0] as Range | undefined;
  if (!range) return null;
  const at = range.getBoundingClientRect();
  let seen = at.width > 0;
  for (let box = range.startContainer.parentElement; box; box = box.parentElement) {
    if (getComputedStyle(box).overflowX === 'visible') continue;
    const frame = box.getBoundingClientRect();
    if (at.left < frame.left - 1 || at.right > frame.right + 1 || at.top < frame.top - 1 || at.bottom > frame.bottom + 1) seen = false;
  }
  return { text: range.toString(), seen };
});

async function openLong(page: Page, openApp: (hash?: string) => Promise<void>) {
  await openApp(`#/chat/claude-code:${LONG}`);
  await expect(page.locator('.chat-column')).toContainText(`Answer ${TURNS - 1}`, { timeout: 30_000 });
}
async function find(page: Page, text: string) {
  await words(page).fill(text);
}

test('a hit in the very first message of a long chat is found, shown in its place, and leads back to the newest', async ({ page, openApp }) => {
  await openLong(page, openApp);
  await page.locator('.chat-scroll').click({ position: { x: 300, y: 200 } });
  await page.keyboard.press('Control+f');
  await expect(words(page)).toBeFocused();
  await find(page, 'GRANITE_CART() call');
  await expect(count(page)).toHaveText('1 of 1');
  await expect.poll(() => current(page)).toEqual({ text: 'granite_cart() call', seen: true });
  await expect(page.locator('.chat-column')).toContainText('Answer 2 with');
  // Only the messages around it are drawn, not the chat up to its end.
  expect(await drawn(page)).toBeLessThan(200);
  await expect(page.locator('.chat-column')).not.toContainText(`Answer ${TURNS - 1}`);
  const newest = page.getByRole('button', { name: 'Go to the latest message' });
  expect(await newest.evaluate((el) => getComputedStyle(el).backgroundColor)).not.toMatch(/^rgba\(.*, 0(\.\d+)?\)$/);
  await newest.click();
  await expect(page.locator('.chat-column')).toContainText(`Answer ${TURNS - 1}`);
  await expect.poll(() => page.locator('.chat-scroll').evaluate((el) => el.scrollHeight - el.scrollTop - el.clientHeight)).toBeLessThan(3);
  await expect(page.getByRole('button', { name: 'Go to the latest message' })).toHaveCount(0);
});

test('the count is exact above 100, Enter and Shift+Enter walk and wrap, Escape gives the focus back', async ({ page, openApp }) => {
  await openLong(page, openApp);
  // This chat is only read from the agent's files, so it has no message box: a button in it had the focus.
  const before = page.getByRole('button', { name: 'Add pane' });
  await before.focus();
  await page.keyboard.press('Control+f');
  await find(page, 'limestone crusher');
  // Read from the end, the last one above comes first.
  await expect(count(page)).toHaveText('150 of 150');
  await expect.poll(() => current(page)).toEqual({ text: 'limestone crusher', seen: true });
  await words(page).press('Enter');
  await expect(count(page)).toHaveText('1 of 150');
  await expect.poll(async () => (await current(page))?.seen).toBe(true);
  await words(page).press('Shift+Enter');
  await expect(count(page)).toHaveText('150 of 150');
  await words(page).press('Shift+Enter');
  await expect(count(page)).toHaveText('149 of 150');
  await bar(page).getByRole('button', { name: 'Next result' }).click();
  await expect(count(page)).toHaveText('150 of 150');
  await find(page, 'no such words');
  await expect(count(page)).toHaveText('No results');
  await words(page).press('Escape');
  await expect(bar(page)).toHaveCount(0);
  await expect(before).toBeFocused();
  expect(await page.evaluate(() => (CSS.highlights.get('find-hit')?.size ?? 0) + (CSS.highlights.get('find-now')?.size ?? 0))).toBe(0);
});

test('a hit in a folded step, a code block, a table and a cut-off message is opened and seen', async ({ page, openApp }) => {
  await openLong(page, openApp);
  await page.locator('.titlebar .chat-actions > summary').click();
  await page.locator('.titlebar').getByRole('button', { name: /^Find in chat/ }).click();
  await expect(words(page)).toBeFocused();
  for (const text of ['--filter "belt (north', 'basalt_marker', 'marble|slab', 'names obsidian']) {
    await find(page, text);
    await expect(count(page)).toHaveText('1 of 1');
    await expect.poll(() => current(page), { message: text }).toEqual({ text, seen: true });
  }
});

test('new messages while the bar is open change the count, not the place', async ({ page, openApp, daemon }) => {
  await openLong(page, openApp);
  await page.locator('.chat-scroll').click({ position: { x: 300, y: 200 } });
  await page.keyboard.press('Control+f');
  await find(page, `Answer ${TURNS - 2} with`);
  await expect(count(page)).toHaveText('1 of 1');
  const top = () => page.locator('.chat-scroll').evaluate((el) => el.scrollTop);
  await expect.poll(async () => (await current(page))?.seen).toBe(true);
  const before = await top();
  const more = lines(LONG, Date.now(), [{ user: 'More?', reply: `Answer ${TURNS - 2} with news.\n\n${'More to read.\n\n'.repeat(30)}` }]).replaceAll(`${LONG}-u0`, `${LONG}-late-u`).replaceAll(`${LONG}-a0`, `${LONG}-late-a`);
  await appendFile(log(daemon.home, LONG), more);
  await expect(count(page)).toHaveText('1 of 2', { timeout: 30_000 });
  expect(Math.abs(await top() - before)).toBeLessThan(2);
});

test('the search across chats opens an old message without drawing the chat up to its end', async ({ page, openApp }) => {
  await openApp();
  await page.getByRole('button', { name: 'Search', exact: true }).click();
  await page.getByRole('tab', { name: 'Messages', exact: true }).click();
  await page.getByRole('textbox', { name: 'Search messages' }).fill('granite_cart');
  await page.locator('.search-hit').first().click();
  await expect(page.locator('.msg-focus')).toContainText('granite_cart()');
  await expect(page.locator('.msg-focus')).toBeInViewport();
  expect(await drawn(page)).toBeLessThan(200);
  // Scrolling on joins the newest messages up again.
  const scroller = page.locator('.chat-scroll');
  await expect(async () => {
    await scroller.evaluate((el) => { el.scrollTop = el.scrollHeight; });
    await expect(page.locator('.chat-column')).toContainText(`Answer ${TURNS - 1}`, { timeout: 500 });
    // What was joined up makes the chat longer: the end is reached when nothing newer is left.
    await expect(page.getByRole('button', { name: 'Go to the latest message' })).toHaveCount(0, { timeout: 500 });
  }).toPass({ timeout: 30_000 });
  const ids = await page.locator('.chat-column [data-ask]').evaluateAll((all) => all.map((el) => el.getAttribute('data-ask')));
  expect(new Set(ids).size).toBe(ids.length);
});

test('the bar opens in the pane being used', async ({ page, openApp }) => {
  await openLong(page, openApp);
  await page.getByRole('button', { name: 'Add pane' }).click();
  await page.getByRole('group', { name: 'Add pane' }).getByRole('button', { name: /Tidy the shed/ }).click();
  const pane = page.locator('.chat-pane');
  await expect(pane).toContainText('The shed is tidy');
  await pane.locator('.chat-scroll').click({ position: { x: 20, y: 20 } });
  await page.keyboard.press('Control+f');
  await expect(pane.getByRole('search', { name: 'Find in this chat' })).toBeVisible();
  await expect(bar(page)).toHaveCount(1);
  await find(page, 'limestone');
  await expect(count(page)).toHaveText('1 of 1');
});

for (const theme of ['Dark', 'Light', 'High contrast']) {
  test(`the bar is accessible in ${theme} and fits 320 px with 44 px targets`, async ({ page, openApp }) => {
    await openLong(page, openApp);
    if (theme === 'High contrast') await page.evaluate(() => { document.documentElement.dataset.contrast = 'high'; });
    else await page.evaluate((it) => { document.documentElement.dataset.theme = it; }, theme.toLowerCase());
    await page.locator('.chat-scroll').click({ position: { x: 300, y: 200 } });
    await page.keyboard.press('Control+f');
    await find(page, 'limestone');
    await expect(count(page)).toHaveText('150 of 150');
    const shots = process.env.FIND_SHOTS;
    if (shots) await page.screenshot({ path: `${shots}/desktop-${theme.toLowerCase().replace(' ', '-')}.png` });
    expect((await new AxeBuilder({ page }).include('.find-bar').analyze()).violations).toEqual([]);
    // On a phone Overview lies over the chat: Find in the chat's menu brings the chat to the front.
    await page.setViewportSize({ width: 320, height: 640 });
    await page.locator('.titlebar .chat-actions > summary').click();
    await page.locator('.titlebar').getByRole('button', { name: /^Find in chat/ }).click();
    await expect(words(page)).toBeFocused();
    await expect(count(page)).toHaveText('150 of 150');
    await words(page).press('Enter');
    await expect(count(page)).toHaveText('1 of 150');
    await expect.poll(async () => (await current(page))?.seen).toBe(true);
    expect((await words(page).boundingBox())!.width).toBeGreaterThan(120);
    for (const button of await bar(page).getByRole('button').all()) {
      const box = (await button.boundingBox())!;
      expect(Math.min(box.width, box.height)).toBeGreaterThanOrEqual(44);
      expect(box.x + box.width).toBeLessThanOrEqual(320);
    }
    if (shots) await page.screenshot({ path: `${shots}/phone-320-${theme.toLowerCase().replace(' ', '-')}.png` });
    await page.evaluate(() => document.documentElement.style.setProperty('--text-scale', '2'));
    expect(await bar(page).evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
    expect((await words(page).boundingBox())!.width).toBeGreaterThan(120);
    if (shots) await page.screenshot({ path: `${shots}/phone-320-text-200-${theme.toLowerCase().replace(' ', '-')}.png` });
  });
}

plain.describe('on a phone whose computer is away', () => {
  let fixture: Awaited<ReturnType<typeof componentFixture>>;
  plain.beforeAll(async () => { plain.setTimeout(90_000); fixture = await componentFixture('fixtures/offline-phone.tsx'); });
  plain.afterAll(async () => { await fixture?.dispose(); });
  plain.use({ hasTouch: true, isMobile: true, viewport: { width: 390, height: 844 } });

  plain('the saved messages are searched, and it says so', async ({ page }) => {
    await page.route('https://offline-phone.test/**', async (route) => {
      const { pathname } = new URL(route.request().url());
      if (pathname === '/fixture.js') return route.fulfill({ contentType: 'application/javascript', body: await readFile(fixture.script, 'utf8') });
      if (pathname === '/app.css') return route.fulfill({ contentType: 'text/css', body: await readFile(path.resolve(__dirname, '../app-ui/app.css'), 'utf8') });
      return route.fulfill({ contentType: 'text/html', body: '<!doctype html><html><head><meta name="viewport" content="width=device-width, initial-scale=1"><script>window.process={env:{}};</script><link rel="stylesheet" href="/app.css"></head><body><div id="root"></div><script src="/fixture.js"></script></body></html>' });
    });
    await page.goto('https://offline-phone.test/');
    await page.getByRole('navigation', { name: 'Main' }).getByRole('button', { name: 'Chats' }).click();
    await page.getByRole('navigation', { name: 'Projects and chats' }).getByRole('button', { name: /Fix auth token refresh/ }).click();
    await expect(page.locator('.md')).toContainText('fixed the race');
    await page.evaluate(() => (window as unknown as { __setOfflineLinkState: (s: string) => void }).__setOfflineLinkState('offline'));
    await page.locator('.titlebar .chat-actions > summary').click();
    await page.locator('.titlebar').getByRole('button', { name: /^Find in chat/ }).click();
    await words(page).fill('the RACE');
    await expect(count(page)).toHaveText('1 of 1');
    await expect(bar(page)).toContainText('Only the messages saved on this device are searched.');
    if (process.env.FIND_SHOTS) await page.screenshot({ path: `${process.env.FIND_SHOTS}/phone-offline.png` });
    await words(page).fill('uncached.log');
    await expect(count(page)).toHaveText('1 of 1');
  });
});
