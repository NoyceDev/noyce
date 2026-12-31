// Coming back to a page shows what it showed before at once, and reads it again behind it.
// Tasks, which ask a service on the internet, are not even asked for again within five minutes.
import type { Page, Request } from '@playwright/test';
import { expect, test } from './fixtures';

const SLOW = 2500;
const PAGES: [string, string][] = [
  ['insights', 'Insights'], ['running', 'Running'], ['pulls', 'Pull requests'], ['automations', 'Automations'], ['tasks', 'Tasks'],
];
const ANSWERS: Record<string, Record<string, unknown>> = {
  pull_requests: {
    type: 'pull_requests', reading: false, machines: [], elsewhere: [], without: [],
    hosts: [{ id: 'd|github', provider: 'github', name: 'GitHub', host: 'github.com', profile: null, projects: 1, left_out: 0, reading: false, read_at: '2026-12-30T10:00:00Z', next_read_in: 40, error: null, unseen: [], asleep: [], more: [] }],
    pull_requests: [{ provider: 'github', repo: 'acme/app', number: 7, title: 'Seen before', url: 'https://github.com/acme/app/pull/7', draft: false, author: 'ada', mine: true, review_requested: false, created_at: '2026-12-29T10:00:00Z', updated_at: '2026-12-30T10:00:00Z', checks: 'passing', review: 'waiting', conflicts: false, source_branch: 'fix/7', target_branch: 'main', fork: false, projects: [], chat_id: null }],
  },
};

async function prepare(page: Page) {
  const asked: string[] = [];
  let slow = false;
  await page.route(/\/api\/v1\//, async (route) => {
    const request = route.request();
    if (/\/changes$/.test(request.url())) return route.fallback();
    const body = request.method() === 'POST' && request.url().endsWith('/command') ? request.postDataJSON() as { type?: string; provider?: string } : null;
    if (body?.type) asked.push(body.type);
    if (slow) await new Promise((done) => setTimeout(done, SLOW));
    if (body?.type === 'tasks') return route.fulfill({ json: { type: 'tasks', provider: body.provider, has_more: false, tasks: [{ id: '1', key: 'ENG-1', provider: body.provider, title: 'Seen before', summary: '', state: 'Todo', url: null, labels: [], assignee: null, updated_at: '2026-12-30T10:00:00Z' }] } });
    const answer = body?.type && ANSWERS[body.type];
    return answer ? route.fulfill({ json: answer }) : route.fallback();
  });
  await page.addInitScript(() => { localStorage.setItem('noyce.tasks.provider', 'linear'); });
  // What is asked and not answered yet. The stream of changes stays open for as long as the app
  // does, so waiting for a network without any request may never end.
  const open = new Set<Request>();
  page.on('request', (it) => { if (/\/api\/v1\//.test(it.url()) && !/\/changes$/.test(it.url())) open.add(it); });
  for (const over of ['requestfinished', 'requestfailed'] as const) page.on(over as 'requestfinished', (it) => { open.delete(it); });
  const answered = async () => {
    for (let since = Date.now(); Date.now() - since < 500; await page.waitForTimeout(50)) if (open.size) since = Date.now();
  };
  return { asked, answered, slowDown: (on: boolean) => { slow = on; } };
}

const loading = (page: Page, inside: string) => page.locator(`${inside} .sk`).filter({ visible: true });

test('every page is there at once when the person comes back', async ({ page, openApp }) => {
  const { asked, answered, slowDown } = await prepare(page);
  await openApp('#/home');
  const go = (to: string) => page.evaluate((hash) => { window.location.hash = `#/${hash}`; }, to);
  for (const [route, title] of PAGES) {
    await go(route);
    await expect(page.getByRole('heading', { name: title, level: 1 })).toBeVisible();
    await expect(loading(page, 'main'), title).toHaveCount(0);
    // Left before its first answer, a page has nothing to come back to.
    if (route === 'pulls' || route === 'tasks') await expect(page.getByText('Seen before').first(), title).toBeVisible();
    await answered();
  }
  const before = asked.filter((type) => type === 'tasks').length;
  await go('home');
  slowDown(true);
  for (const [route, title] of PAGES) {
    await go(route);
    await expect(page.getByRole('heading', { name: title, level: 1 })).toBeVisible();
    expect.soft(await loading(page, 'main').count(), `${title} shows placeholders again`).toBe(0);
    if (route === 'pulls' || route === 'tasks') await expect.soft(page.getByText('Seen before').first(), title).toBeVisible({ timeout: 500 });
  }
  expect.soft(asked.filter((type) => type === 'tasks').length, 'tasks asked for again').toBe(before);
  // The person asks: it is read again.
  slowDown(false);
  await page.getByRole('button', { name: 'Refresh', exact: true }).click();
  await expect.poll(() => asked.filter((type) => type === 'tasks').length).toBe(before + 1);
});

test('every settings page is there at once when the person comes back', async ({ page, openApp }) => {
  const { slowDown } = await prepare(page);
  await openApp('#/settings');
  const nav = page.getByRole('navigation', { name: 'Settings sections' });
  const names = await nav.locator('.set-nav-group .nav-row:visible').evaluateAll((rows) => rows.map((row) => row.querySelector('.ellipsis')?.textContent?.trim() ?? ''));
  expect(names.length).toBeGreaterThan(20);
  const show = (name: string) => nav.getByRole('button', { name, exact: true }).click();
  for (const name of names) {
    await show(name);
    await expect(page.locator('#settings-title')).toHaveText(name);
    await expect(loading(page, '.set-body'), name).toHaveCount(0);
  }
  slowDown(true);
  for (const name of names) {
    await show(name);
    await expect(page.locator('#settings-title')).toHaveText(name);
    expect.soft(await loading(page, '.set-body').count(), `${name} shows placeholders again`).toBe(0);
  }
});

test('a link to a settings page opens that page', async ({ page, openApp }) => {
  await openApp('#/settings/mcp-servers');
  await expect(page.locator('#settings-title')).toHaveText('MCP servers');
});
