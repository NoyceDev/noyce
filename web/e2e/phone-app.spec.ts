// The page as the Android app runs it: signed in, over the relay to a real desktop, with a stand-in
// for the app's own side. What a push has it do, and what its status notification says.
import { mkdir, readdir, readFile, writeFile } from 'node:fs/promises';
import path from 'node:path';
import { expect, type Page, test } from '@playwright/test';
import { type Away, startCloud, startComputer } from './machines';
import { type Daemon, seed } from './daemon';

const OWNER = '10000000-0000-0000-0000-000000000001';
const DESK = 'b'.repeat(32);
test.use({ hasTouch: true, isMobile: true, viewport: { width: 393, height: 851 }, deviceScaleFactor: 2,
  // The page is handed out by the test, so Chromium takes the relay on this computer for a stranger's.
  launchOptions: { args: ['--disable-features=LocalNetworkAccessChecks'] } });

let cloud: Away, desk: Daemon;
test.beforeAll(async () => {
  cloud = await startCloud();
  desk = await startComputer(cloud, DESK, 'Laptop', { seedWith: (home) => seed(home, false) });
  const on = await fetch(`${desk.base}/api/v1/remote/devices`, { method: 'POST', headers: { Authorization: `Bearer ${desk.token}`, 'Content-Type': 'application/json' }, body: JSON.stringify({ type: 'enable_account_access', remote_access_confirmed: true }) });
  expect(on.ok).toBe(true);
});
test.afterAll(async () => { await desk?.stop(); cloud?.stop(); });

/** Shares every chat on the computer with the phone, once there are `count`. */
async function share(count: number): Promise<void> {
  const headers = { Authorization: `Bearer ${desk.token}`, 'Content-Type': 'application/json' };
  const ids = async () => ((await (await fetch(`${desk.base}/api/v1/sessions?limit=50`, { headers })).json()) as { sessions?: { id: string }[] }).sessions?.map((it) => it.id) ?? [];
  await expect.poll(async () => (await ids()).length, { timeout: 20_000 }).toBe(count);
  for (const id of await ids()) {
    const on = await fetch(`${desk.base}/api/v1/sessions/${encodeURIComponent(id)}/remote`, { method: 'POST', headers, body: JSON.stringify({ remote_exposed: true }) });
    expect(on.ok).toBe(true);
  }
}

type Phone = { told: (null | { title: string; chip: string; face: string })[]; woke: number; opened: string[]; allowed: boolean; widgets: null | Record<string, unknown> };
const phone = (page: Page) => page.evaluate(() => (window as unknown as { phone: Phone }).phone);

/** How many chats the phone holds for when its computer is away. */
const savedChats = (page: Page) => page.evaluate((name) => new Promise<number>((resolve) => {
  const open = indexedDB.open(name);
  open.onsuccess = () => {
    const db = open.result;
    const done = (n: number) => { db.close(); resolve(n); };
    if (!db.objectStoreNames.contains('chats')) return done(0);
    const count = db.transaction('chats').objectStore('chats').count();
    count.onsuccess = () => done(count.result);
  };
}), 'noyce-offline-history-v1');

async function openPhone(page: Page, published = false): Promise<void> {
  // The account's directory, wherever the page looks for it.
  await page.route(/supabase\.co\//, async (route) => {
    const asked = route.request();
    const url = new URL(asked.url());
    if (!url.pathname.startsWith('/rest/v1/')) return route.fulfill({ json: {} });
    const answer = await fetch(`http://${cloud.url}${url.pathname}${url.search}`, { method: asked.method(), body: asked.postData() ?? undefined });
    const rows = await answer.json();
    // Usage is not published to the account unless the person turns that on.
    if (!published && Array.isArray(rows)) for (const row of rows) delete row.live_snapshot;
    return route.fulfill({ status: answer.status, json: rows, headers: { 'access-control-allow-origin': '*' } });
  });
  await page.route(`${desk.base}/console`, async (route) => {
    const html = await (await fetch(desk.consoleUrl)).text();
    return route.fulfill({ contentType: 'text/html', body: html.replace('data-source="local"', 'data-source="account"') });
  });
  await page.addInitScript((owner) => {
    const user = { id: owner, email: 'person@example.com', user_metadata: {} };
    localStorage.setItem('sb-jjnuxngvhuvxkxrfmnqx-auth-token', JSON.stringify({ access_token: 'test', refresh_token: 'test', expires_at: 4102444800, expires_in: 3600, token_type: 'bearer', user }));
    const it: Phone = { told: [], woke: 0, opened: [], allowed: true, widgets: null };
    Object.assign(window, {
      phone: it,
      Capacitor: { isNativePlatform: () => true, Plugins: {
        WidgetBridge: {
          setStatus: async ({ json }: { json: string | null }) => { it.told.push(json ? JSON.parse(json) : null); return { on: Boolean(json) }; },
          setSystemBars: async () => undefined, setPushKey: async () => undefined, setSnapshot: async ({ json }: { json: string }) => { it.widgets = JSON.parse(json); },
          woke: async () => { it.woke += 1; },
          liveUpdates: async () => ({ blocked: true }),
          openSettings: async ({ page: which }: { page: string }) => { it.opened.push(which); },
        },
      } },
    });
    Object.defineProperty(Notification, 'permission', { get: () => (it.allowed ? 'granted' : 'denied') });
    Notification.requestPermission = async () => (it.allowed ? 'granted' : 'denied');
  }, OWNER);
  // The console of this checkout, also when the desktop was built before its last change.
  await page.route('**/app/app.js', (route) => route.fulfill({ path: path.resolve(__dirname, '../../crates/daemon/src/app-ui.js'), contentType: 'text/javascript' }));
  await page.goto(`${desk.base}/console`);
  await expect(page.locator('.app')).toBeVisible();
  await expect.poll(() => page.evaluate(() => 'noyceWake' in window)).toBe(true);
}

test('a push has the page make its link again and says when it is up to date', async ({ page }) => {
  await share(2);
  await openPhone(page);
  await expect.poll(() => savedChats(page), { timeout: 15_000 }).toBe(2);
  // The phone sleeps and its link breaks; meanwhile an agent starts another chat on the computer.
  cloud.cut(true);
  const day = path.join(desk.home, 'codex', 'sessions', '2026', '11', '06');
  const id = '44444444-4444-4444-8444-444444444444';
  const [first] = (await readdir(day)).filter((it) => it.endsWith('.jsonl'));
  await writeFile(path.join(day, `rollout-2026-11-06T11-00-00-${id}.jsonl`), (await readFile(path.join(day, first), 'utf8')).replaceAll('id_0003', id));
  await share(3);
  expect(await savedChats(page)).toBe(2);
  cloud.cut(false);
  await page.evaluate(() => (window as unknown as { noyceWake(): void }).noyceWake());
  // By the time it says so, and Android may stop the app, the new chat is on the phone.
  await page.waitForFunction(() => (window as unknown as { phone: Phone }).phone.woke === 1, undefined, { timeout: 12_000 });
  expect(await savedChats(page)).toBe(3);
});

for (const published of [false, true]) test(`the home-screen widgets are filled from the computer, with usage ${published ? '' : 'not '}published to the account`, async ({ page }) => {
  await openPhone(page, published);
  await expect.poll(async () => (await phone(page)).widgets, { timeout: 20_000 }).toMatchObject({ host_name: 'Laptop', remote_enabled: true });
  const { widgets } = await phone(page);
  expect((widgets?.heatmap as { days: unknown[] }).days.length).toBeGreaterThan(0);
  expect(widgets?.today).toMatchObject({ tokens: expect.any(Number) });
  expect(JSON.stringify(widgets)).not.toContain('title');
});

test('Stay connected is off until it is chosen, and says what it costs', async ({ page }) => {
  await openPhone(page);
  await page.getByRole('navigation', { name: 'Main' }).getByRole('button', { name: 'Settings' }).click();
  const settings = page.getByRole('dialog');
  await settings.getByRole('button', { name: 'Notifications' }).click();
  const choice = settings.getByRole('radiogroup', { name: 'Stay connected' });
  await expect(choice.getByRole('radio', { name: 'Off' })).toBeChecked();
  await expect(settings.getByText('It uses more battery.')).toBeVisible();
  // The page was opened before the computer answered; it fills in by itself.
  await expect(settings.getByRole('switch', { name: 'Only chats started in Noyce' })).toBeVisible();
  expect((await phone(page)).told).toEqual([]);

  await page.evaluate(() => { (window as unknown as { phone: Phone }).phone.allowed = false; });
  await choice.getByRole('radio', { name: 'Always' }).click();
  await expect(settings.getByText('Notifications were not allowed')).toBeVisible();
  await expect(choice.getByRole('radio', { name: 'Off' })).toBeChecked();

  await page.evaluate(() => { (window as unknown as { phone: Phone }).phone.allowed = true; });
  await choice.getByRole('radio', { name: 'Always' }).click();
  await expect.poll(async () => (await phone(page)).told.at(-1)?.title).toBe('Connected to Laptop');
  await settings.getByRole('button', { name: 'Phone settings' }).click();
  await settings.getByRole('button', { name: 'Turn on' }).click();
  expect((await phone(page)).opened).toEqual(['battery', 'live']);
  await choice.scrollIntoViewIfNeeded();
  if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/stay-connected.png` });

  await choice.getByRole('radio', { name: 'Off' }).click();
  await expect.poll(async () => (await phone(page)).told.at(-1)).toBe(null);
});

for (const away of [false, true]) test(`no Settings page is empty on the phone${away ? ' while its computer is away' : ''}`, async ({ page }) => {
  await openPhone(page);
  if (away) cloud.cut(true);
  try {
    await page.getByRole('navigation', { name: 'Main' }).getByRole('button', { name: 'Settings' }).click();
    const settings = page.getByRole('dialog');
    const names = await settings.getByRole('navigation', { name: 'Settings sections' }).locator('.set-nav-group:not(.set-mobile-insights) .nav-row .grow').allInnerTexts();
    expect(names).toContain('About');
    for (const name of names) {
      await settings.getByRole('navigation', { name: 'Settings sections' }).getByRole('button', { name, exact: false }).filter({ has: page.getByText(name, { exact: true }) }).click();
      await expect(settings.getByRole('heading', { level: 1, name, exact: true })).toBeVisible();
      // What the page says below its title. A page that never gets further than loading is empty too.
      const says = () => settings.locator('.set-body').evaluate((body) => [...body.children].filter((it) => !it.matches('.set-head')).map((it) => (it as HTMLElement).innerText.trim()).join(''));
      await expect.soft.poll(says, { message: `${name} is empty`, timeout: 10_000 }).not.toBe('');
      await settings.getByRole('button', { name: 'Back to settings' }).click();
    }
  } finally {
    if (away) cloud.cut(false);
  }
});

test('a phone does not offer the computer\'s browser, which it cannot show', async ({ page }) => {
  await openPhone(page);
  const places = page.getByRole('navigation', { name: 'Projects and chats' });
  await expect(places.getByRole('button', { name: 'Insights', exact: true })).toBeVisible();
  await expect(places.getByRole('button', { name: 'Browser', exact: true })).toHaveCount(0);
  // A link to it says where it is, and asks the computer for nothing it does not give a phone.
  await page.evaluate(() => { location.hash = '#/browser'; });
  await expect(page.getByText('The browser is on your computer')).toBeVisible();
  await expect(page.getByText('Unsupported remote command')).toHaveCount(0);
});

// The owner's report: the phone listed a chat's subagents as chats of their own, the desktop does
// not. A subagent whose chat is not on the phone was one of them.
test('a subagent is inside its chat on the phone, never a chat of its own', async ({ page }) => {
  test.setTimeout(120_000);
  const headers = { Authorization: `Bearer ${desk.token}`, 'Content-Type': 'application/json' };
  const post = async (route: string, body: unknown) => expect((await fetch(`${desk.base}/api/v1/${route}`, { method: 'POST', headers, body: JSON.stringify(body) })).ok, route).toBe(true);
  // A Claude Code chat that gave two subagents a task each.
  const parent = '55555555-5555-4555-8555-555555555555';
  const dir = path.join(desk.home, 'claude', 'projects', '-work-helpers-demo');
  const ago = (seconds: number) => new Date(Date.now() - seconds * 1000).toISOString();
  const line = (row: Record<string, unknown>) => JSON.stringify({ cwd: '/work/helpers-demo', sessionId: parent, version: '2.1.353', gitBranch: 'main', entrypoint: 'cli', ...row });
  await mkdir(path.join(dir, parent, 'subagents'), { recursive: true });
  await writeFile(path.join(dir, `${parent}.jsonl`), [
    line({ parentUuid: null, isSidechain: false, type: 'user', uuid: 'u1', timestamp: ago(60), message: { role: 'user', content: 'Plan the cart rewrite' } }),
    line({ parentUuid: 'u1', isSidechain: false, type: 'assistant', uuid: 'a1', requestId: 'r1', timestamp: ago(58), message: { model: 'claude-opus-5', id: 'm1', type: 'message', role: 'assistant', stop_reason: 'tool_use', content: [
      { type: 'tool_use', id: 't1', name: 'Agent', input: { description: 'Inspect helper alpha', prompt: 'Inspect helper alpha' } },
      { type: 'tool_use', id: 't2', name: 'Agent', input: { description: 'Inspect helper beta', prompt: 'Inspect helper beta' } },
    ] } }),
    line({ parentUuid: 'a1', isSidechain: false, type: 'user', uuid: 'u2', timestamp: ago(40), message: { role: 'user', content: [
      { type: 'tool_result', tool_use_id: 't1', content: [{ type: 'text', text: 'Nothing to change.' }] },
      { type: 'tool_result', tool_use_id: 't2', content: [{ type: 'text', text: 'Nothing to change.' }] },
    ] } }),
    line({ parentUuid: 'u2', isSidechain: false, type: 'assistant', uuid: 'a2', requestId: 'r2', timestamp: ago(38), message: { model: 'claude-opus-5', id: 'm2', type: 'message', role: 'assistant', stop_reason: 'end_turn', content: [{ type: 'text', text: 'Both looked; the plan stands.' }] } }),
  ].join('\n') + '\n');
  for (const id of ['alpha', 'beta']) {
    await writeFile(path.join(dir, parent, 'subagents', `agent-${id}.jsonl`), [
      line({ parentUuid: null, isSidechain: true, agentId: id, type: 'user', uuid: `${id}-u`, timestamp: ago(55), message: { role: 'user', content: `Inspect helper ${id}` } }),
      line({ parentUuid: `${id}-u`, isSidechain: true, agentId: id, type: 'assistant', uuid: `${id}-a`, requestId: `${id}-r`, timestamp: ago(45), message: { model: 'claude-haiku-5', id: `${id}-m`, type: 'message', role: 'assistant', stop_reason: 'end_turn', content: [{ type: 'text', text: 'Nothing to change.' }] } }),
    ].join('\n') + '\n');
  }
  // The computer lists one chat, with the two inside it.
  type Row = { id: string; title?: string | null; subagent_count?: number };
  let chat: Row | undefined;
  await expect.poll(async () => {
    const body = await (await fetch(`${desk.base}/api/v1/sessions?page=1&limit=50&include_subagents=true`, { headers })).json() as { sessions?: Row[] } | Row[];
    const rows = Array.isArray(body) ? body : body.sessions ?? [];
    expect(rows.filter((row) => /helper/i.test(row.title ?? ''))).toEqual([]);
    chat = rows.find((row) => row.id.includes(parent));
    return chat?.title ? chat.subagent_count : -1;
  }, { timeout: 60_000 }).toBe(2);
  const places = page.getByRole('navigation', { name: 'Projects and chats' });
  const project = places.locator('.folder', { hasText: 'helpers-demo' });
  // Every chat is shown on the phone except this one: its subagents stay off the phone with it.
  await post('remote/toggle', { share_all: true });
  try {
    await post(`sessions/${encodeURIComponent(chat!.id)}/remote`, { remote_exposed: false });
    await openPhone(page);
    // The computer's own list, not a saved one: this phone has saved nothing yet.
    await expect(places.locator('.chat-row').first()).toBeVisible({ timeout: 20_000 });
    await expect.poll(() => savedChats(page), { timeout: 20_000 }).toBeGreaterThan(0);
    await expect(project).toHaveCount(0);
    await expect(page.getByText(/Inspect helper/)).toHaveCount(0);
    // Shown again: the chat once among the recent ones and once in its project, and no row for a subagent.
    await post(`sessions/${encodeURIComponent(chat!.id)}/remote`, { remote_exposed: true });
    await expect(project).toBeVisible({ timeout: 30_000 });
    for (const place of [places.getByRole('region', { name: 'Recent' }), places.locator('.tree')]) {
      await expect(place.locator('.chat-row .title', { hasText: chat!.title! })).toHaveCount(1);
    }
    await expect(places.locator('.chat-row .title', { hasText: /helper/i })).toHaveCount(0);
    await expect(page.getByText(/Inspect helper/)).toHaveCount(0);
  } finally {
    await post('remote/toggle', { share_all: false });
  }
});
