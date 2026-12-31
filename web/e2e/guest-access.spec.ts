// An owner shares a chat and a guest sees it: a real Noyce, the relay that is deployed, the console
// and the guest's own page, each in a browser of its own.
import { type ChildProcess, spawn } from 'node:child_process';
import { appendFile, mkdir, readFile, writeFile } from 'node:fs/promises';
import { createServer as createSite, type Server } from 'node:http';
import { type AddressInfo, createServer } from 'node:net';
import path from 'node:path';
import { pathToFileURL } from 'node:url';
import { type Browser, type BrowserContext, expect, type Page, test } from '@playwright/test';
import { componentFixture } from './component-fixture';
import { type Daemon, startDaemon } from './daemon';
import { AxeBuilder } from './fixtures';

const ID = '51515151-5151-4151-8151-515151515151';
const CHAT = `claude-code:${ID}`;
const LOG = `claude/projects/-work-shop/${ID}.jsonl`;
/** A folder and a command that only the owner may see. */
const FOLDER = '/home/owner-account/plans';
const COMMAND = 'cat /etc/only-for-the-owner';

let line = 0;
/** One line of Claude Code's own log, as Claude Code writes it. */
function logged(role: 'user' | 'assistant', content: unknown): string {
  line += 1;
  const message = role === 'user' ? { role, content }
    : { id: `msg_${line}`, type: 'message', role, model: 'claude-sonnet-4-5', content, usage: { input_tokens: 1, output_tokens: 1 } };
  return `${JSON.stringify({ type: role, uuid: `guest-${line}`, sessionId: ID, timestamp: new Date().toISOString(), cwd: '/work/shop', message })}\n`;
}
async function seedWith(home: string): Promise<void> {
  await mkdir(path.dirname(path.join(home, LOG)), { recursive: true });
  await writeFile(path.join(home, LOG), [
    logged('user', `Add a dark theme to the shop\n\nAttached files:\n- ${FOLDER}/theme plan.md`),
    logged('assistant', [{ type: 'text', text: 'I look at the styles first.' }]),
    logged('assistant', [{ type: 'tool_use', id: 'toolu_1', name: 'Bash', input: { command: COMMAND } }]),
    logged('user', [{ type: 'tool_result', tool_use_id: 'toolu_1', content: 'what-the-command-printed' }]),
    logged('assistant', [{ type: 'text', text: 'The dark theme is **ready**.' }]),
  ].join(''));
}
let relay: ChildProcess, relayUrl: string, desk: Daemon, site: string, server: Server, fixture: Awaited<ReturnType<typeof componentFixture>>;

test.beforeAll(async () => {
  const free = createServer();
  await new Promise<void>((resolve) => free.listen(0, '127.0.0.1', resolve));
  const { port } = free.address() as AddressInfo;
  await new Promise((resolve) => free.close(resolve));
  relay = spawn(process.execPath, ['--import', pathToFileURL(path.join(__dirname, 'ws-from-playwright.mjs')).href, path.join(__dirname, '../../workers/remote-relay/fly/server.mjs')], { env: { ...process.env, PORT: String(port) }, stdio: ['ignore', 'pipe', 'inherit'] });
  await new Promise<void>((resolve) => relay.stdout!.on('data', (it) => String(it).includes('listening') && resolve()));
  relayUrl = `ws://127.0.0.1:${port}/relay`;
  fixture = await componentFixture('fixtures/join-page.tsx');
  const script = await readFile(fixture.script);
  server = createSite((request, reply) => {
    const file = request.url === '/join.js' ? 'text/javascript' : request.url === '/join' ? 'text/html' : null;
    reply.writeHead(file ? 200 : 404, { 'content-type': file ?? 'text/plain' });
    reply.end(file === 'text/javascript' ? script : file ? '<!doctype html><html lang="en"><title>Noyce</title><meta name="viewport" content="width=device-width, initial-scale=1"><body><div id="root"></div><script src="/join.js"></script></body></html>' : '');
  });
  await new Promise<void>((resolve) => server.listen(0, '127.0.0.1', resolve));
  site = `http://127.0.0.1:${(server.address() as AddressInfo).port}`;
  desk = await startDaemon({ seedWith, env: { NOYCE_REMOTE_RELAY_URL: relayUrl } });
});
test.afterAll(async () => { relay?.kill(); server?.close(); await desk?.stop(); await fixture?.dispose(); });
test.beforeEach(async () => {
  const { guests } = await owners('GET') as { guests: { id: string; state: string }[] };
  for (const it of guests) if (it.state !== 'ended') await owners('POST', { op: 'end', id: it.id });
});

async function owners(method: 'GET' | 'POST', body?: object): Promise<unknown> {
  const reply = await fetch(`${desk.base}/api/v1/guests`, { method, headers: { Authorization: `Bearer ${desk.token}`, 'Content-Type': 'application/json' }, body: body && JSON.stringify(body) });
  return reply.json();
}

/** A person of their own, with the guest page as noyce.dev serves it and the relay of this test. */
async function guest(browser: Browser, link: string, options: Parameters<Browser['newContext']>[0] = {}): Promise<{ context: BrowserContext; at: Page }> {
  const context = await browser.newContext(options);
  await context.addInitScript((to) => {
    const Real = WebSocket;
    window.WebSocket = class extends Real { constructor(url: string | URL) { super(String(url).replace('wss://relay.noyce.dev/relay', to)); } } as typeof WebSocket;
  }, relayUrl);
  const at = await context.newPage();
  await at.goto(link.replace('https://noyce.dev/', `${site}/`));
  return { context, at };
}

async function openChat(at: Page): Promise<void> {
  await at.goto(`${desk.consoleUrl}#/chat/${encodeURIComponent(CHAT)}`);
  await expect(at.locator('section[data-pane="chat"] [data-event-id]').first()).toBeVisible({ timeout: 30_000 });
}

/** The owner makes a link in the console. */
async function share(at: Page, level?: 'Suggest'): Promise<string> {
  await at.getByRole('button', { name: 'Share chat' }).click();
  const dialog = at.getByRole('dialog', { name: 'Share this chat' });
  if (level) await dialog.getByRole('radio', { name: level }).click();
  await dialog.getByRole('button', { name: 'Make a link' }).click();
  return dialog.getByLabel('Send this link to one person. It works once.').inputValue();
}

test('a guest sees nothing until the owner lets them in, then the chat as it goes on, until access ends', async ({ page: owner, browser }) => {
  await openChat(owner);
  const link = await share(owner);
  expect(link).toMatch(/^https:\/\/noyce\.dev\/join#[0-9a-f]{32}\.[0-9a-f]{64}\.[0-9a-f]{64}$/);
  const dialog = owner.getByRole('dialog', { name: 'Share this chat' });
  await expect(dialog.getByRole('list', { name: 'People with access' })).toContainText('Link not used yet');

  const { context, at } = await guest(browser, link);
  await at.getByLabel('Your name, so they know who asks').fill('Mia');
  // The secret is gone from the address before anything connects.
  expect(new URL(at.url()).hash).toMatch(/^#[0-9a-f]{32}$/);
  await at.getByRole('button', { name: 'Ask to come in' }).click();
  await expect(at.getByRole('heading', { name: 'Read this code out to them' })).toBeVisible();
  const code = await at.locator('.join-code').innerText();
  expect(code).toMatch(/^\d{3} \d{3}$/);
  await expect(at.locator('[data-event-id]')).toHaveCount(0);

  const asks = dialog.getByRole('listitem').filter({ hasText: 'Mia asks to see this chat' });
  await expect(asks).toContainText(code);
  await asks.getByRole('button', { name: 'Let in' }).click();
  await expect(at.locator('.reply', { hasText: 'The dark theme is ready.' })).toBeVisible();
  // They see that a tool ran and which file was attached, not what the tool did or where the file is.
  await expect(at.locator('.join-steps')).toHaveText('1 step: Bash');
  await expect(at.getByRole('button', { name: 'Earlier messages' })).toHaveCount(0);
  await expect(at.locator('.bubble-wrap')).toContainText('theme plan.md');
  for (const secret of [FOLDER, COMMAND, 'what-the-command-printed', '/work/shop']) expect(await at.content()).not.toContain(secret);
  await expect(at.getByText('You can read, until')).toBeVisible();
  await expect(at.getByRole('textbox')).toHaveCount(0);
  await expect(dialog.getByRole('listitem').filter({ hasText: 'Mia' })).toContainText('Here now');

  // What the agent says next shows by itself.
  await appendFile(path.join(desk.home, LOG), logged('assistant', [{ type: 'text', text: 'All **green** for the guest.' }]));
  await expect(at.locator('.reply', { hasText: 'All green for the guest.' })).toBeVisible({ timeout: 20_000 });

  // The link is used up: whoever gets hold of it now learns nothing.
  const late = await guest(browser, link);
  await late.at.getByLabel('Your name, so they know who asks').fill('Eve');
  await late.at.getByRole('button', { name: 'Ask to come in' }).click();
  // While the guest is there the relay lets nobody else into their room.
  await expect(late.at.getByRole('heading', { name: 'No answer yet' })).toBeVisible();
  await at.goto('about:blank');
  await expect(late.at.getByRole('heading', { name: 'You cannot come in with this link' })).toBeVisible({ timeout: 30_000 });
  await late.context.close();

  // The same browser comes back by itself, also after somebody else tried.
  await at.goBack();
  await expect(at.locator('.reply', { hasText: 'All green for the guest.' })).toBeVisible({ timeout: 20_000 });

  await dialog.getByRole('button', { name: 'End access: Mia' }).click();
  await expect(at.getByRole('heading', { name: 'Your access has ended' })).toBeVisible();
  await expect(at.locator('[data-event-id]')).toHaveCount(0);
  await at.reload();
  await expect(at.getByRole('heading', { name: 'Open the whole link again' })).toBeVisible();
  await context.close();
});

test('a suggestion waits above the message box and nothing goes to the agent without the owner', async ({ page: owner, browser }) => {
  await openChat(owner);
  const link = await share(owner, 'Suggest');
  await owner.keyboard.press('Escape');
  const { context, at } = await guest(browser, link);
  await at.getByLabel('Your name, so they know who asks').fill('Mia');
  await at.getByRole('button', { name: 'Ask to come in' }).click();
  // With the dialog closed the question stands in the chat.
  const bar = owner.getByRole('region', { name: 'Guests' });
  await expect(bar).toContainText('Mia asks to see this chat');
  await bar.getByRole('button', { name: 'Let in' }).click();
  await expect(bar).toHaveCount(0);

  const box = at.getByRole('textbox', { name: 'Suggest a message' });
  await box.fill('Please also test Linux <b>now</b>');
  await box.press('Enter');
  const mine = at.getByRole('list', { name: 'Your suggestions' });
  await expect(mine).toContainText('Waits for an answer');
  await expect(box).toHaveValue('');
  await expect(bar).toContainText('Mia suggests this message:');
  await expect(bar).toContainText('Please also test Linux <b>now</b>');
  await bar.getByRole('button', { name: 'Decline' }).click();
  await expect(bar).toHaveCount(0);
  await expect(mine).toContainText('Declined');

  await box.fill('Never mind');
  await at.getByRole('button', { name: 'Suggest', exact: true }).click();
  await expect(bar).toContainText('Never mind');
  await at.getByRole('button', { name: 'Take back' }).click();
  await expect(bar).toHaveCount(0);

  // Less access counts at once.
  await owner.getByRole('button', { name: 'Share chat' }).click();
  await owner.getByRole('dialog').getByRole('combobox', { name: 'What Mia may do' }).click();
  await owner.getByRole('option', { name: 'View' }).click();
  await expect(box).toHaveCount(0);
  await expect(at.locator('.reply').first()).toBeVisible();
  await context.close();
});

test('the guest page says what is wrong with a link, and fits a phone', async ({ page: owner, browser }) => {
  const broken = await guest(browser, 'https://noyce.dev/join#abc', { viewport: { width: 390, height: 780 } });
  await expect(broken.at.getByRole('heading', { name: 'This link is not complete' })).toBeVisible();
  await broken.context.close();
  await openChat(owner);
  const link = await share(owner, 'Suggest');
  expect((await new AxeBuilder({ page: owner }).include('.share-chat').analyze()).violations).toEqual([]);
  const { context, at } = await guest(browser, link, { viewport: { width: 390, height: 780 } });
  const looks = async () => {
    expect((await new AxeBuilder({ page: at }).analyze()).violations).toEqual([]);
    expect(await at.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
  };
  await looks();
  await at.getByLabel('Your name, so they know who asks').fill('Mia');
  await at.getByRole('button', { name: 'Ask to come in' }).click();
  await expect(at.locator('.join-code')).toBeVisible();
  await looks();
  await owner.getByRole('dialog').getByRole('button', { name: 'Let in' }).click();
  await expect(at.locator('.reply').first()).toBeVisible();
  await looks();
  if (process.env.SHOTS) {
    await at.screenshot({ path: `${process.env.SHOTS}/guest-phone.png` });
    await owner.screenshot({ path: `${process.env.SHOTS}/owner.png` });
  }
  await context.close();
});

test('in a narrow window Share chat is in the menu of the chat', async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await openChat(page);
  await expect(page.getByRole('button', { name: 'Share chat' })).toHaveCount(0);
  const menu = page.locator('.titlebar summary[title="Chat actions"]');
  await menu.click();
  await page.getByRole('button', { name: 'Share chat' }).click();
  const dialog = page.getByRole('dialog', { name: 'Share this chat' });
  await dialog.getByRole('button', { name: 'Make a link' }).click();
  await expect(dialog.getByLabel('Send this link to one person. It works once.')).toHaveValue(/\/join#/);
  await page.keyboard.press('Escape');
  await expect(dialog).toHaveCount(0);
  await expect(menu).toBeFocused();
});
