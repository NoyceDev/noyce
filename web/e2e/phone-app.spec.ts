// The page as the Android app runs it: signed in, over the relay to a real desktop, with a stand-in
// for the app's own side. What a push has it do, and what its status notification says.
import { readdir, readFile, writeFile } from 'node:fs/promises';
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
