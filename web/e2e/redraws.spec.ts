// An open chat stays still while other agents work: what another chat's agent writes must not make
// the open transcript be drawn again, and of the sidebar only the row it concerns.
import { appendFile, mkdir, readFile, writeFile } from 'node:fs/promises';
import path from 'node:path';
import type { Page } from '@playwright/test';
import { type Daemon, startDaemon } from './daemon';
import { expect, test } from './fixtures';
import { countRedraws } from './redraws';

const OPEN = '44444444-4444-4444-8444-444444444444';
const OTHER = '55555555-5555-4555-8555-555555555555';
const TURNS = 60;
const NEWS = 8;

const folder = (home: string) => path.join(home, 'claude', 'projects', '-workspace-shop');
const logOf = (home: string, session: string) => path.join(folder(home), `${session}.jsonl`);

/** One line of a Claude Code log, as `claude` writes it. */
function line(session: string, n: number, role: 'user' | 'assistant', content: object[], at: number): string {
  return JSON.stringify({
    parentUuid: null, isSidechain: false, type: role, uuid: `${session}-${n}`, sessionId: session, cwd: '/workspace/shop', version: '2.1.252', userType: 'external', gitBranch: 'main',
    timestamp: new Date(at).toISOString(),
    message: role === 'user' ? { role, content } : { role, content, id: `msg-${session}-${n}`, type: 'message', model: 'claude-opus-5', stop_reason: 'end_turn', usage: { input_tokens: 10, output_tokens: 20 } },
  }) + '\n';
}
const words = (text: string) => [{ type: 'text', text }];

/** Two chats of ordinary shape: questions, tool steps, and replies with a list and some code. */
async function seedChats(home: string) {
  await mkdir(folder(home), { recursive: true });
  for (const [session, name] of [[OPEN, 'Open chat'], [OTHER, 'Other chat']]) {
    let log = '';
    let n = 0;
    const from = Date.now() - 3 * 60 * 60_000;
    for (let turn = 0; turn < TURNS; turn++) {
      const at = from + turn * 60_000;
      log += line(session, n++, 'user', words(`${name}: question ${turn} about the checkout page`), at);
      log += line(session, n++, 'assistant', [{ type: 'tool_use', id: `tool-${session}-${turn}`, name: 'Bash', input: { command: 'npm test' } }], at + 5_000);
      log += line(session, n++, 'assistant', words(`Answer ${turn}. What changed:\n\n- the total is **rounded once**\n- \`cart.ts\` reads the price list\n\n\`\`\`ts\nexport const total = (rows: number[]) => rows.reduce((sum, row) => sum + row, 0);\n\`\`\``), at + 10_000);
    }
    await writeFile(logOf(home, session), log);
  }
}

const row = (page: Page, name: string) => page.getByRole('navigation', { name: 'Projects and chats' }).locator('.chat-row').filter({ hasText: name });
const lastReply = (page: Page) => page.locator('.chat-column .reply').last();

let daemon: Daemon;
test.beforeAll(async () => { daemon = await startDaemon({ seedWith: seedChats }); });
test.afterAll(async () => { await daemon.stop(); });

/** Opens the console on the chat that stays open. `NOYCE_E2E_APP_UI` tests a bundle not yet built into the binary. */
async function open(page: Page) {
  const bundle = process.env.NOYCE_E2E_APP_UI;
  if (bundle) {
    const body = await readFile(bundle);
    await page.route(/\/app\/app\.js$/, (route) => route.fulfill({ body, contentType: 'text/javascript; charset=utf-8' }));
  }
  await page.goto(`${daemon.consoleUrl}#/`);
  await row(page, 'Open chat').click();
  await expect(page.locator('.chat-column')).toContainText(`Answer ${TURNS - 1}`);
}

test('a message in another chat does not redraw the open transcript', async ({ page }) => {
  const redraws = await countRedraws(page);
  await open(page);
  // The first reads after opening (approvals, setup, changes) settle.
  await page.waitForTimeout(6_000);
  await redraws.reset();
  for (let n = 0; n < NEWS; n++) {
    await appendFile(logOf(daemon.home, OTHER), line(OTHER, 1_000 + n, 'assistant', words(`News ${n}`), Date.now()));
    await page.waitForTimeout(2_000);
  }
  const { transcript, sidebar } = await redraws.since();
  console.log(`${NEWS} messages in another chat: transcript redrawn ${transcript.times} times (${transcript.elements} elements), sidebar ${sidebar.times} times (${sidebar.elements} elements)`);
  // The news did arrive: the other chat moved to now.
  await expect(row(page, 'Other chat').locator('.when')).toHaveText('now');
  expect(transcript.times, 'the open transcript is drawn again because of another chat').toBe(0);
});

test('opened steps stay open, and only they, when earlier messages load', async ({ page }) => {
  await open(page);
  const groups = page.locator('.chat-column .tool-line');
  await groups.last().click();
  await expect(groups.last()).toHaveAttribute('aria-expanded', 'true');
  const shown = await groups.count();
  await page.locator('.chat-scroll').evaluate((el) => el.scrollTo(0, 0));
  await expect.poll(() => groups.count()).toBeGreaterThan(shown);
  await expect(groups.last()).toHaveAttribute('aria-expanded', 'true');
  await expect(page.locator('.chat-column .tool-line[aria-expanded="true"]')).toHaveCount(1);
});

test('a chat read before shows at once, and what is new replaces it behind', async ({ page }) => {
  await open(page);
  await row(page, 'Other chat').click();
  await expect(page.locator('.chat-column')).toContainText('Other chat: question');
  // From now on the computer takes its time.
  let release = () => undefined as void;
  const slow = new Promise<void>((resolve) => { release = resolve; });
  await page.route(/\/api\/v1\/sessions\/[^/]+\/chat\?/, async (route) => { await slow; await route.continue(); });
  await row(page, 'Open chat').click();
  await expect(lastReply(page)).toContainText(`Answer ${TURNS - 1}`, { timeout: 1_000 });
  expect(await page.locator('.chat-scroll').evaluate((el) => el.scrollHeight - el.scrollTop - el.clientHeight), 'opens at its end').toBeLessThan(80);
  await expect(page.getByText('Getting the latest messages.')).toBeVisible();
  await appendFile(logOf(daemon.home, OPEN), line(OPEN, 2_000, 'assistant', words('Written meanwhile'), Date.now()));
  release();
  await expect(lastReply(page)).toContainText('Written meanwhile');
  await expect(page.getByText('Getting the latest messages.')).toBeHidden();
});

test('approvals are read when one arises, not for every message the agent writes', async ({ page }) => {
  await open(page);
  await page.waitForTimeout(3_000);
  const read = { messages: 0, approvals: 0 };
  page.on('request', (request) => {
    const { pathname } = new URL(request.url());
    if (/\/sessions\/[^/]+\/chat$/.test(pathname)) read.messages += 1;
    if (request.method() === 'GET' && pathname === '/api/v1/approvals') read.approvals += 1;
  });
  for (let n = 0; n < NEWS; n++) {
    await appendFile(logOf(daemon.home, OPEN), line(OPEN, 3_000 + n, 'assistant', words(`Part ${n}`), Date.now()));
    await expect(lastReply(page)).toContainText(`Part ${n}`);
  }
  console.log(`${NEWS} messages in the open chat: messages read ${read.messages} times, approvals ${read.approvals} times`);
  // The timers read both; each message reads only the messages.
  expect(read.messages - read.approvals, 'approvals are read again for every message').toBeGreaterThanOrEqual(NEWS / 2);

  const asked = Date.now();
  const made = await page.request.post(`${new URL(daemon.consoleUrl).origin}/api/v1/approvals`, {
    headers: { Authorization: `Bearer ${daemon.token}` },
    data: { agent: 'claude-code', session_id: `claude-code:${OPEN}`, tool: 'Bash', summary: 'Run: npm publish' },
  });
  expect(made.ok()).toBe(true);
  await expect(page.locator('.chat-column').getByText('Run: npm publish')).toBeVisible({ timeout: 2_000 });
  console.log(`a request showed after ${Date.now() - asked} ms`);
});

test('a check for approvals that fails is said quietly, and as an error only when it lasts', async ({ page }) => {
  await page.clock.install();
  await open(page);
  await page.route('**/api/v1/approvals', (route) => route.abort());
  const bar = page.getByRole('region', { name: 'Waiting for you' });
  await expect(async () => {
    await page.clock.runFor(4_000);
    await expect(bar.getByRole('status')).toHaveText('Checking for approvals takes longer than usual. Retrying.', { timeout: 200 });
  }).toPass();
  await expect(bar.getByRole('alert')).toHaveCount(0);
  await page.clock.runFor(70_000);
  await expect(async () => {
    await page.clock.runFor(4_000);
    await expect(bar.getByRole('alert')).toContainText('Could not check approvals.', { timeout: 200 });
  }).toPass();
  await page.unroute('**/api/v1/approvals');
  await expect(async () => {
    await page.clock.runFor(4_000);
    await expect(bar).toBeHidden({ timeout: 200 });
  }).toPass();
});
