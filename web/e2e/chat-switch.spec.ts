// Going to another chat while the slow side reads (Git, pull requests, worker plans) are under way,
// and what is on screen of a message that waited once the agent has it.
import { appendFile, mkdir, readFile, writeFile } from 'node:fs/promises';
import http from 'node:http';
import type { AddressInfo } from 'node:net';
import path from 'node:path';
import type { Page } from '@playwright/test';
import { type Daemon, startDaemon } from './daemon';
import { expect, test } from './fixtures';

const FIRST = '44444444-4444-4444-8444-444444444444';
const SECOND = '55555555-5555-4555-8555-555555555555';
const PIXEL = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==';
const SLOW = ['git_pr_status', 'session_changes', 'orchestration_list', 'git_repo_state', 'git_stashes', 'worktree_status', 'workers_list', 'conflicts'];
const SLOW_MS = 3000;

const logOf = (home: string, session: string) => path.join(home, 'claude', 'projects', '-workspace-shop', `${session}.jsonl`);
function line(session: string, n: number, role: 'user' | 'assistant', content: object[], at: number): string {
  return JSON.stringify({
    parentUuid: null, isSidechain: false, type: role, uuid: `${session}-${n}`, sessionId: session, cwd: '/workspace/shop', version: '2.1.252', userType: 'external', gitBranch: 'main', timestamp: new Date(at).toISOString(),
    message: role === 'user' ? { role, content } : { role, content, id: `msg-${session}-${n}`, type: 'message', model: 'claude-opus-5', stop_reason: 'end_turn', usage: { input_tokens: 10, output_tokens: 20 } },
  }) + '\n';
}
const words = (text: string) => ({ type: 'text', text });
const picture = { type: 'image', source: { type: 'base64', media_type: 'image/png', data: PIXEL } };

let daemon: Daemon;
let slow: http.Server;
let slowUrl = '';
test.beforeAll(async () => {
  daemon = await startDaemon({
    seedWith: async (home) => {
      await mkdir(path.dirname(logOf(home, FIRST)), { recursive: true });
      const at = Date.now() - 60 * 60_000;
      for (const [session, name] of [[FIRST, 'First chat'], [SECOND, 'Second chat']]) {
        await writeFile(logOf(home, session), line(session, 0, 'user', [words(`${name}: what about the checkout page`), ...(session === FIRST ? [picture, picture] : [])], at)
          + line(session, 1, 'assistant', [words(`The answer of the ${name.toLowerCase()}.`)], at + 5000));
      }
    },
  });
  // The same daemon, with side reads as slow as in a large repository.
  const target = new URL(daemon.consoleUrl);
  slow = http.createServer((req, res) => {
    const parts: Buffer[] = [];
    req.on('data', (part: Buffer) => parts.push(part));
    req.on('end', () => {
      const body = Buffer.concat(parts);
      const late = SLOW.some((type) => body.includes(`"type":"${type}"`)) || req.url?.includes('/model-catalog');
      const headers = { ...req.headers, host: target.host, ...(req.headers.origin ? { origin: target.origin } : {}) };
      setTimeout(() => {
        const up = http.request({ host: target.hostname, port: target.port, method: req.method, path: req.url, headers }, (answer) => { res.writeHead(answer.statusCode ?? 502, answer.headers); answer.pipe(res); });
        up.on('error', () => res.destroy());
        res.on('close', () => up.destroy());
        up.end(body);
      }, late ? SLOW_MS : 0);
    });
  });
  await new Promise<void>((done) => { slow.listen(0, '127.0.0.1', done); });
  slowUrl = daemon.consoleUrl.replace(target.host, `127.0.0.1:${(slow.address() as AddressInfo).port}`);
});
test.afterAll(async () => { slow.closeAllConnections(); slow.close(); await daemon.stop(); });

/** `NOYCE_E2E_APP_UI` tests a bundle not yet built into the binary. */
async function open(page: Page, url: string) {
  const bundle = process.env.NOYCE_E2E_APP_UI;
  if (bundle) {
    const body = await readFile(bundle);
    await page.route(/\/app\/app\.js$/, (route) => route.fulfill({ body, contentType: 'text/javascript; charset=utf-8' }));
  }
  await page.goto(`${url}#/`);
}
const row = (page: Page, name: string) => page.getByRole('navigation', { name: 'Projects and chats' }).locator('.chat-row').filter({ hasText: name });

test('another chat opens at once while slow reads are under way', async ({ page }) => {
  await open(page, slowUrl);
  await row(page, 'First chat').click();
  await expect(page.locator('.chat-column')).toContainText('The answer of the first chat.', { timeout: 15_000 });
  const began = Date.now();
  await row(page, 'Second chat').click();
  await expect(page.locator('.chat-column')).toContainText('The answer of the second chat.', { timeout: 15_000 });
  const took = Date.now() - began;
  console.log(`the other chat was there after ${took} ms`);
  expect(took).toBeLessThan(SLOW_MS / 2);
});

test('a message that waited is not shown twice once the agent has it', async ({ page }) => {
  // The queue is read before the desktop has noted the delivery, and says it still waits.
  await page.route('**/api/v1/command', (route) => (route.request().postDataJSON().type === 'schedules'
    ? route.fulfill({ json: { type: 'schedules', messages: [{ id: 'q1', text: 'use the new prices', status: 'delivering', due_at: 0 }] } })
    : route.fallback()));
  await open(page, daemon.consoleUrl);
  await row(page, 'First chat').click();
  const queued = page.getByRole('group', { name: 'Queued messages' });
  await expect(queued).toContainText('use the new prices');
  await appendFile(logOf(daemon.home, FIRST), line(FIRST, 2, 'user', [words('use the new prices')], Date.now() + 1000));
  await expect(page.locator('.chat-column').getByText('use the new prices')).toHaveCount(1);
  await expect(queued).toBeHidden();
});

test('on a phone every tool of the picture viewer is in reach', async ({ page }) => {
  await page.setViewportSize({ width: 360, height: 740 });
  await page.goto(`${daemon.consoleUrl}#/chat/${encodeURIComponent(`claude-code:${FIRST}`)}`);
  await page.locator('.chat-column img').first().click();
  const tools = page.getByRole('toolbar', { name: 'Images and zoom' });
  await expect(tools.getByRole('button', { name: 'Select area' })).toBeVisible();
  const out = await tools.evaluate((bar) => [bar, ...bar.querySelectorAll('button')].filter((it) => { const box = it.getBoundingClientRect(); return box.left < 0 || box.right > innerWidth; }).length);
  expect(out).toBe(0);
});
