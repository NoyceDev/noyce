// The message Claude Code suggests next, grey in Noyce's empty message box: Tab (or Use on touch)
// puts it in the box for editing, nothing sends it, and it is offered only while nothing waits.
import { mkdir, writeFile } from 'node:fs/promises';
import path from 'node:path';
import type { Page } from '@playwright/test';
import { startDaemon, type Daemon } from './daemon';
import { AxeBuilder, expect, setTheme, test } from './fixtures';

const IDS = ['66666666-6666-4666-8666-666666666666', '77777777-7777-4777-8777-777777777777'];
const SUGGESTED = 'Now the third one, add cherries at the end.';
const USUAL = /^Reply, @ to mention files/;

let daemon: Daemon;
test.beforeAll(async () => {
  daemon = await startDaemon({ seedWith: async (home: string) => {
    const dir = path.join(home, 'claude', 'projects', '-work-suggest-demo');
    await mkdir(dir, { recursive: true });
    for (const [n, id] of IDS.entries()) {
      const shared = { cwd: '/work/suggest-demo', sessionId: id, version: '2.1.358', entrypoint: 'cli', isSidechain: false };
      const at = (s: number) => new Date(Date.now() - (600 + n * 60 - s) * 1000).toISOString();
      await writeFile(path.join(dir, `${id}.jsonl`), [
        { ...shared, parentUuid: null, type: 'user', uuid: 'u', timestamp: at(0), message: { role: 'user', content: `Sort list ${n + 1}` } },
        { ...shared, parentUuid: 'u', type: 'assistant', uuid: 'a', requestId: 'r', timestamp: at(2), message: { model: 'claude-opus-5', id: 'm', type: 'message', role: 'assistant', stop_reason: 'end_turn', content: [{ type: 'text', text: `List ${n + 1} is sorted.` }] } },
      ].map((row) => JSON.stringify(row)).join('\n') + '\n');
    }
  } });
});
test.afterAll(async () => { await daemon?.stop(); });

interface Agent { setup: Record<string, unknown>; row: Record<string, unknown>; sent: string[] }

/** Opens a chat Noyce holds. What its agent reports is `agent.setup`, read again on every poll. */
async function open(page: Page, setup: Record<string, unknown> = { suggestion: SUGGESTED }, row: Record<string, unknown> = {}): Promise<Agent> {
  const agent: Agent = { setup, row, sent: [] };
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await page.route(/\/api\/v1\/sessions(\?.*)?$/, async (route) => {
    const response = await route.fetch();
    const body = await response.json();
    for (const it of (Array.isArray(body) ? body : body.sessions) || []) Object.assign(it, { managed: true, ...agent.row });
    await route.fulfill({ response, json: body });
  });
  await page.route('**/api/v1/command', (route) => {
    const request = route.request().postDataJSON();
    if (request.type === 'setup') {
      const first = String(request.session_id).includes(IDS[0]);
      return route.fulfill({ json: { type: 'setup', blocker: null, busy: null, hosted: true, agent: 'Claude Code', capabilities: { suggestions: true }, ...(first ? agent.setup : { suggestion: null }) } });
    }
    if (/prompt|send/.test(request.type)) agent.sent.push(JSON.stringify(request));
    return route.fallback();
  });
  await page.goto(`${daemon.consoleUrl}#/chat/${encodeURIComponent(`claude-code:${IDS[0]}`)}`);
  await expect(page.getByText('List 1 is sorted.')).toBeVisible({ timeout: 30_000 });
  return agent;
}
const box = (page: Page) => page.locator('#composer-input');
const use = (page: Page) => page.getByRole('button', { name: 'Use the suggested message' });

test('Tab puts the suggestion in the box to edit, and nothing sends it', async ({ page }) => {
  const agent = await open(page);
  await expect(box(page)).toHaveAttribute('placeholder', SUGGESTED);
  await expect(use(page)).toHaveText(/Tab/);
  await box(page).focus();
  // Enter on the empty box sends nothing.
  await page.keyboard.press('Enter');
  await expect(box(page)).toHaveValue('');
  // Shift+Tab still moves away, and so does Tab once the box holds text.
  await page.keyboard.press('Shift+Tab');
  await expect(box(page)).not.toBeFocused();
  await expect(box(page)).toHaveValue('');
  await box(page).focus();
  await page.keyboard.press('Tab');
  await expect(box(page)).toHaveValue(SUGGESTED);
  await expect(box(page)).toBeFocused();
  await expect(use(page)).toHaveCount(0);
  await page.keyboard.type(' Thanks');
  await expect(box(page)).toHaveValue(`${SUGGESTED} Thanks`);
  await page.keyboard.press('Tab');
  await expect(box(page)).not.toBeFocused();
  expect(agent.sent).toEqual([]);
});

test('typing hides it, erasing brings it back, Escape hides it until another comes', async ({ page }) => {
  const agent = await open(page);
  await expect(use(page)).toBeVisible();
  await box(page).pressSequentially('a');
  await expect(use(page)).toHaveCount(0);
  await page.keyboard.press('Backspace');
  await expect(use(page)).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(box(page)).toHaveAttribute('placeholder', USUAL);
  await expect(use(page)).toHaveCount(0);
  // Without a suggestion Tab moves focus as ever.
  await expect(box(page)).toBeFocused();
  await page.keyboard.press('Tab');
  await expect(box(page)).not.toBeFocused();
  await expect(box(page)).toHaveValue('');
  agent.setup = { suggestion: 'Run the tests' };
  await expect(box(page)).toHaveAttribute('placeholder', 'Run the tests', { timeout: 10_000 });
});

test('it goes when the agent stops offering it and when another chat opens', async ({ page }) => {
  const agent = await open(page);
  await expect(use(page)).toBeVisible();
  await page.goto(`${daemon.consoleUrl}#/chat/${encodeURIComponent(`claude-code:${IDS[1]}`)}`);
  await expect(page.getByText('List 2 is sorted.')).toBeVisible();
  await expect(box(page)).toHaveAttribute('placeholder', USUAL);
  await page.goto(`${daemon.consoleUrl}#/chat/${encodeURIComponent(`claude-code:${IDS[0]}`)}`);
  await expect(use(page)).toBeVisible();
  agent.setup = { suggestion: null };
  await expect(use(page)).toHaveCount(0, { timeout: 10_000 });
  await expect(box(page)).toHaveAttribute('placeholder', USUAL);
});

for (const [name, setup, row] of [
  ['works', { busy: true }, {}],
  ['waits for an answer in its terminal', { blocker: 'permission' }, {}],
  ['has a queued message', {}, { delivery_capability: { queued_count: 1 } }],
] as const) {
  test(`nothing is offered while the agent ${name}`, async ({ page }) => {
    const agent = await open(page, { suggestion: SUGGESTED, ...setup }, row);
    const asked = page.waitForResponse((r) => r.url().endsWith('/command') && r.request().postDataJSON().type === 'setup');
    await asked;
    await page.waitForTimeout(300);
    await expect(use(page)).toHaveCount(0);
    await expect(box(page)).not.toHaveAttribute('placeholder', SUGGESTED);
    // The same reading without the reason offers it: the check above did not pass by accident.
    agent.setup = { suggestion: SUGGESTED };
    agent.row = {};
    await page.reload();
    await expect(use(page)).toBeVisible({ timeout: 30_000 });
  });
}

test('nothing is offered with a file attached', async ({ page }) => {
  await open(page);
  await expect(use(page)).toBeVisible();
  await page.locator('input.control-file').first().setInputFiles({ name: 'notes.txt', mimeType: 'text/plain', buffer: Buffer.from('pears') });
  await expect(use(page)).toHaveCount(0);
});

test('it moves nothing, reads politely and passes axe in both themes', async ({ page }) => {
  const agent = await open(page, { suggestion: null });
  await expect(box(page)).toHaveAttribute('placeholder', USUAL);
  const places = () => page.evaluate(() => ['.composer', '#composer-input', '.composer .bar', '.composer .send', '.composer .model-btn'].map((it) => {
    const r = document.querySelector(it)!.getBoundingClientRect();
    return [it, r.x, r.y, r.width, r.height].join(' ');
  }));
  const before = await places();
  agent.setup = { suggestion: `${SUGGESTED} ${'And a lot more words that never fit on the one line. '.repeat(4)}`.trim() };
  await page.reload();
  await expect(use(page)).toBeVisible({ timeout: 30_000 });
  expect(await places()).toEqual(before);
  const [line, key] = [(await box(page).boundingBox())!, (await use(page).boundingBox())!];
  expect(Math.abs(line.y + line.height / 2 - key.y - key.height / 2)).toBeLessThan(1);
  const said = page.getByRole('status').filter({ hasText: 'Suggested message:' });
  await expect(said).toContainText('Press Tab to edit it.');
  await expect(box(page)).toHaveAttribute('aria-describedby', (await said.getAttribute('id'))!);
  for (const theme of ['light', 'dark']) {
    await setTheme(page, theme);
    const { violations } = await new AxeBuilder({ page }).include('.composer').analyze();
    expect(violations.flatMap((v) => v.nodes.map((n) => `${v.id}: ${n.html}`)), theme).toEqual([]);
  }
});

test.describe('on a phone', () => {
  test.use({ viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true });
  test('Use puts it in the box; tapping the text only opens the box', async ({ page }) => {
    const agent = await open(page);
    await expect(use(page)).toHaveText(/Use/);
    const target = (await use(page).boundingBox())!;
    expect(Math.min(target.width, target.height)).toBeGreaterThanOrEqual(44);
    const send = (await page.locator('.composer .send').boundingBox())!;
    expect(target.x + target.width).toBeLessThanOrEqual(send.x);
    await box(page).tap({ position: { x: 20, y: 20 } });
    await expect(box(page)).toBeFocused();
    await expect(box(page)).toHaveValue('');
    await use(page).tap();
    await expect(box(page)).toHaveValue(SUGGESTED);
    expect(agent.sent).toEqual([]);
  });
});

test('one switch in Settings turns it off', async ({ page }) => {
  await page.goto(`${daemon.consoleUrl}#settings`);
  await page.getByRole('navigation', { name: 'Settings sections' }).getByRole('button', { name: 'Agents', exact: true }).click();
  const row = page.getByRole('switch', { name: 'Suggested messages' });
  await expect(row).toBeChecked({ timeout: 30_000 });
  const saved = page.waitForRequest((r) => r.url().endsWith('/settings/features') && r.method() === 'POST');
  await row.click();
  expect((await saved).postDataJSON().suggested_messages_enabled).toBe(false);
  await expect(row).not.toBeChecked();
});
