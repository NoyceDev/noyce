import { AxeBuilder, expect, test } from './fixtures';

// A phone opens on Home: who waits, what works, the last chats, and New chat under the thumb.
test.use({ hasTouch: true, isMobile: true, viewport: { width: 390, height: 844 }, claudeInstalled: true });

type Row = Record<string, unknown>;

/** The one chat of the fixture, as several: one waits, one works, and two in another project rest. */
async function someChats(page: import('@playwright/test').Page) {
  await page.route(/\/api\/v1\/sessions\?/, async (route) => {
    const response = await route.fetch();
    const json = await response.json() as { sessions: Row[] };
    const first = json.sessions[0];
    const now = Date.now();
    const like = (id: string, title: string, state: string, minutes: number, more: Row = {}) =>
      ({ ...first, id, title, status: state, live: undefined, last_event_at: new Date(now - minutes * 60_000).toISOString(), ...more });
    json.sessions = [first,
      like('codex:prices', 'Check the bread prices', 'waiting_for_you', 3),
      like('codex:oven', 'Fix the oven timer', 'working', 1, { project_id: 'bakery', project_name: 'bakery' }),
      like('codex:menu', 'Write the menu', 'idle', 90, { project_id: 'cafe', project_name: 'cafe' }),
    ];
    await route.fulfill({ response, json });
  });
}

test('a phone opens on Home, and every way back leads there', async ({ page, openApp }) => {
  await openApp();
  const tabs = page.getByRole('navigation', { name: 'Main' });
  const home = page.getByRole('navigation', { name: 'Projects and chats' });
  await expect(home).toBeVisible();
  await expect(tabs.getByRole('button')).toHaveText(['Home', 'Jake', 'Tasks', 'Settings']);
  await expect(tabs.getByRole('button', { name: 'Home' })).toHaveAttribute('aria-current', 'page');

  // New chat is one tap away, at the bottom, and Back leads home again.
  const add = home.getByRole('button', { name: 'New chat', exact: true });
  const box = (await add.boundingBox())!;
  expect(box.y).toBeGreaterThan(844 / 2);
  await add.click();
  await expect(page.locator('#composer-input')).toBeVisible();
  await expect(home).toBeHidden();
  await page.getByRole('button', { name: 'Back to Home' }).click();
  await expect(home).toBeVisible();

  for (const name of ['Insights', 'Running', 'Automations', 'Browser', 'Pull requests', 'Hosts']) {
    await home.getByRole('button', { name, exact: true }).click();
    await expect(home).toBeHidden();
    await expect(tabs.getByRole('button', { name: 'Home' })).toHaveAttribute('aria-current', 'page');
    await page.getByRole('button', { name: 'Back to Home' }).click();
    await expect(home).toBeVisible();
  }
});

test('a link to a chat opens that chat, not Home', async ({ page, openApp }) => {
  await openApp('#/tasks');
  await expect(page.getByRole('navigation', { name: 'Projects and chats' })).toBeHidden();
  await expect(page.getByRole('navigation', { name: 'Main' }).getByRole('button', { name: 'Tasks' })).toHaveAttribute('aria-current', 'page');
});

test('Home begins with who waits, then what works, then the last chats', async ({ page, openApp }) => {
  await someChats(page);
  await openApp();
  const home = page.getByRole('navigation', { name: 'Projects and chats' });
  const needs = home.getByRole('region', { name: 'Needs you' });
  await expect(needs.locator('.chat-row')).toHaveCount(1);
  await expect(needs).toContainText('Check the bread prices');
  await expect(home.getByRole('region', { name: 'Working now' })).toContainText('Fix the oven timer');
  await expect(home.getByRole('region', { name: 'Recent' })).toContainText('Write the menu');
  expect(await home.getByRole('heading').allTextContents()).toEqual(['Needs you', 'Working now', 'Recent']);
  expect(await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth)).toBeLessThanOrEqual(0);
  const { violations } = await new AxeBuilder({ page }).analyze();
  expect(violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.target).join(' ')}`)).toEqual([]);
  await needs.locator('.chat-row').click();
  await expect(page).toHaveURL(/#\/chat\/codex%3Aprices/);
});

test('a short phone and a long list keep New chat in reach and scroll as one page', async ({ page, openApp }) => {
  await page.setViewportSize({ width: 360, height: 560 });
  await someChats(page);
  await openApp();
  const home = page.getByRole('navigation', { name: 'Projects and chats' });
  const add = home.getByRole('button', { name: 'New chat', exact: true });
  await expect(home.getByRole('region', { name: 'Recent' })).toBeVisible();
  const before = (await add.boundingBox())!.y;
  await home.evaluate((it) => it.scrollTo(0, it.scrollHeight));
  expect(Math.abs((await add.boundingBox())!.y - before)).toBeLessThan(2);
  expect(before + 52).toBeLessThanOrEqual(560 - 64);
  // The last row can be scrolled clear of the button.
  const last = home.locator('.tree').locator('button:visible').last();
  expect((await last.boundingBox())!.y + (await last.boundingBox())!.height).toBeLessThanOrEqual(before);
});

test('what waits for an answer shows on Home too', async ({ page, openApp }) => {
  await page.route('**/api/v1/approvals', (route) => route.fulfill({ json: { items: [{ id: 'a1', session_id: 'codex:prices', tool_name: 'Bash', summary: 'Run the price check', created_at: new Date().toISOString() }] } }));
  await openApp();
  const bar = page.getByRole('region', { name: 'Waiting for you' });
  await expect(bar).toBeVisible();
  const home = (await page.getByRole('navigation', { name: 'Projects and chats' }).boundingBox())!;
  const asks = (await bar.boundingBox())!;
  expect(home.y).toBeGreaterThanOrEqual(asks.y + asks.height - 1);
});

test('archiving the chat that was open keeps you on Home', async ({ page, openApp }) => {
  await openApp();
  const home = page.getByRole('navigation', { name: 'Projects and chats' });
  await home.locator('.chat-row').first().click();
  await expect(home).toBeHidden();
  await page.getByRole('button', { name: 'Back to Home' }).click();
  await home.getByLabel(/^Actions for /).first().click();
  await page.getByRole('group', { name: 'Chat actions' }).getByRole('button', { name: 'Archive', exact: true }).click();
  await expect(page.getByText('Chat archived.')).toBeVisible();
  await expect(home).toBeVisible();
  await expect(page.locator('#composer-input')).toBeHidden();
  // The tests after this one use the same chat.
  await page.getByRole('button', { name: 'Undo', exact: true }).click();
  await expect(home.locator('.chat-row').first()).toBeVisible();
});
