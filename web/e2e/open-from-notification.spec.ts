// A tap on a notification opens its chat with the message in it, before the computer answers, on
// whichever of the person's computers it is. Two real computers, the relay, and a stand-in for the
// Android app. `NOTIFY_MEASURE=1` prints how long it takes over a slow link; with
// `NOTIFY_OLD_CONSOLE=<file>` the same is measured with an older console.
import { createCipheriv, randomBytes } from 'node:crypto';
import { appendFile, mkdir, writeFile } from 'node:fs/promises';
import path from 'node:path';
import { type BrowserContext, expect, type Page, test } from '@playwright/test';
import type { Daemon } from './daemon';
import { type Away, startCloud, startComputer } from './machines';

const OWNER = '10000000-0000-0000-0000-000000000001';
const LAPTOP = 'b'.repeat(32), TOWER = 'd'.repeat(32), SHED = 'e'.repeat(32), DEN = 'a'.repeat(32);
const CARTS = 'c1000000-0000-4000-8000-000000000001', PRICES = 'c1000000-0000-4000-8000-000000000002', NIGHT = 'c1000000-0000-4000-8000-000000000003', OLD = 'c1000000-0000-4000-8000-000000000004';
const measure = Boolean(process.env.NOTIFY_MEASURE), old = process.env.NOTIFY_OLD_CONSOLE;
const consoleFile = old ?? path.resolve(__dirname, '../../crates/daemon/src/app-ui.js');

test.use({ actionTimeout: 10_000, hasTouch: true, isMobile: true, viewport: { width: 393, height: 851 }, launchOptions: { args: ['--disable-features=LocalNetworkAccessChecks'] } });

let cloud: Away, laptop: Daemon, tower: Daemon, shed: Daemon;
const logOf = (home: string, chat: string) => path.join(home, 'claude', 'projects', '-work-shop', `${chat}.jsonl`);
const line = (chat: string, n: number, role: 'user' | 'assistant', text: string, at: number) => `${JSON.stringify({
  parentUuid: null, isSidechain: false, type: role, uuid: `${chat}-${n}`, sessionId: chat, cwd: '/work/shop', version: '2.1.252', userType: 'external', gitBranch: 'main', timestamp: new Date(at).toISOString(),
  message: role === 'user' ? { role, content: [{ type: 'text', text }] } : { role, content: [{ type: 'text', text }], id: `msg-${chat}-${n}`, type: 'message', model: 'claude-opus-5', stop_reason: 'end_turn', usage: { input_tokens: 10, output_tokens: 20 } },
})}\n`;
const HOUR = 3_600_000;
const chats = (...all: [string, string][]) => async (home: string) => {
  await mkdir(path.dirname(logOf(home, CARTS)), { recursive: true });
  for (const [chat, title] of all) await writeFile(logOf(home, chat), line(chat, 0, 'user', title, Date.now() - HOUR) + line(chat, 1, 'assistant', `First answer about ${title}.`, Date.now() - HOUR + 1000));
};
const api = async <T,>(desk: Daemon, at: string, body?: object): Promise<T> => {
  const answer = await fetch(`${desk.base}/api/v1/${at}`, { method: body ? 'POST' : 'GET', headers: { Authorization: `Bearer ${desk.token}`, 'Content-Type': 'application/json' }, body: body && JSON.stringify(body) });
  expect(answer.ok, at).toBe(true);
  return answer.json() as Promise<T>;
};
type Event = { event_id: string; content: string; created_at: string };
const lastSaid = async (desk: Daemon, id: string) => (await api<Event[]>(desk, `sessions/${encodeURIComponent(id)}/chat`)).at(-1)!;
/** The id the computer gives a chat: the agent may stand before the log's own. */
const idOf = async (desk: Daemon, chat: string) => {
  let id = '';
  await expect.poll(async () => { id = (await api<{ sessions: { id: string }[] }>(desk, 'sessions?limit=50')).sessions.find((it) => it.id.includes(chat))?.id ?? ''; return id; }, { timeout: 20_000 }).not.toBe('');
  return id;
};
async function computer(id: string, name: string, ...all: [string, string][]): Promise<Daemon> {
  const desk = await startComputer(cloud, id, name, { seedWith: chats(...all) });
  await api(desk, 'remote/devices', { type: 'enable_account_access', remote_access_confirmed: true });
  for (const [chat] of all) await api(desk, `sessions/${encodeURIComponent(await idOf(desk, chat))}/remote`, { remote_exposed: true });
  return desk;
}
test.beforeAll(async () => {
  test.setTimeout(120_000);
  cloud = await startCloud();
  laptop = await computer(LAPTOP, 'Laptop', [CARTS, 'empty carts'], [PRICES, 'price list']);
  tower = await computer(TOWER, 'Tower', [NIGHT, 'nightly build']);
  shed = await computer(SHED, 'Shed', [OLD, 'old shed']);
});
test.afterAll(async () => { await Promise.all([laptop, tower, shed].map((it) => it?.stop())); cloud?.stop(); });

type Words = { title: string; body: string; desktop: string; chat: string; message: { id: string; agent: string; at: string; text: string; cut: boolean } };
type App = { tap(url: string): void; came(sealed: string, chat: string): void };

/** A phone of the person. What it keeps outlives a closed page, as in the app. */
async function phone(context: BrowserContext, selected = LAPTOP): Promise<void> {
  await context.route(/supabase\.co\//, async (route) => {
    const asked = route.request(), url = new URL(asked.url());
    if (!url.pathname.startsWith('/rest/v1/')) return route.fulfill({ json: {} });
    const answer = await fetch(`http://${cloud.url}${url.pathname}${url.search}`, { method: asked.method(), body: asked.postData() ?? undefined });
    return route.fulfill({ status: answer.status, json: await answer.json(), headers: { 'access-control-allow-origin': '*' } });
  });
  const html = (await (await fetch(laptop.consoleUrl)).text()).replace('data-source="local"', 'data-source="account"');
  await context.route(`${laptop.base}/console`, (route) => route.fulfill({ contentType: 'text/html', body: html }));
  await context.route('**/app/app.js', (route) => route.fulfill({ path: consoleFile, contentType: 'text/javascript' }));
  await context.addInitScript(({ owner, first }) => {
    const user = { id: owner, email: 'person@example.com', user_metadata: {} };
    localStorage.setItem('sb-jjnuxngvhuvxkxrfmnqx-auth-token', JSON.stringify({ access_token: 'test', refresh_token: 'test', expires_at: 4102444800, expires_in: 3600, token_type: 'bearer', user }));
    localStorage.setItem('noyce-native-push', 'granted');
    if (!localStorage.getItem('noyce-active-host')) localStorage.setItem('noyce-active-host', first);
    type Tap = (it: { notification: { data: { url: string } } }) => void;
    let heard: Tap | null = null;
    const kept = () => JSON.parse(localStorage.getItem('test-app') ?? '{"owner":"","boxes":[]}') as { owner: string; boxes: { chat: string; at: number; sealed: string }[] };
    const keep = (it: object) => localStorage.setItem('test-app', JSON.stringify(it));
    const tap = (url: string) => { if (heard) heard({ notification: { data: { url } } }); else sessionStorage.setItem('test-tap', url); };
    // The app holds the tap that started it until the page listens.
    const listen = (event: string, take: Tap) => {
      if (event !== 'pushNotificationActionPerformed') return;
      heard = take;
      const waiting = localStorage.getItem('test-tap') ?? sessionStorage.getItem('test-tap');
      localStorage.removeItem('test-tap'); sessionStorage.removeItem('test-tap');
      if (waiting) setTimeout(() => tap(waiting));
    };
    Object.assign(window, {
      app: { tap, came: (sealed: string, chat: string) => { const it = kept(); if (it.owner) keep({ ...it, boxes: [{ chat, at: Date.now(), sealed }, ...it.boxes] }); } } satisfies App,
      Capacitor: { isNativePlatform: () => true, Plugins: {
        PushNotifications: { addListener: async (event: string, take: Tap) => listen(event, take), requestPermissions: async () => ({ receive: 'denied' }), register: async () => undefined },
        WidgetBridge: {
          setStatus: async () => ({ on: false }), setSystemBars: async () => undefined, setSnapshot: async () => undefined, woke: async () => undefined,
          setPushKey: async ({ key }: { key: string }) => { localStorage.setItem('test-key', key); },
          keepPushed: async ({ owner: who }: { owner: string }) => { if (kept().owner !== who) keep({ owner: who, boxes: [] }); },
          pushed: async () => kept(),
          dropPushed: async ({ sealed }: { sealed: string }) => { const it = kept(); keep({ ...it, boxes: sealed ? it.boxes.filter((b) => b.sealed !== sealed) : [] }); },
        },
      } },
    });
  }, { owner: OWNER, first: selected });
}
async function open(context: BrowserContext): Promise<Page> {
  const page = await context.newPage();
  await page.goto(`${laptop.base}/console`, { waitUntil: 'commit' });
  return page;
}
const saved = (page: Page) => page.evaluate(() => new Promise<string[]>((resolve) => {
  const asked = indexedDB.open('noyce-offline-history-v1');
  asked.onsuccess = () => {
    const db = asked.result, done = (it: string[]) => { db.close(); resolve(it); };
    if (!db.objectStoreNames.contains('chats')) return done([]);
    const rows = db.transaction('chats').objectStore('chats').getAll();
    rows.onsuccess = () => done(rows.result.map((it: { chatId: string }) => it.chatId));
  };
  asked.onupgradeneeded = () => asked.transaction!.abort();
  asked.onerror = () => resolve([]);
}));
/** Opens the phone and waits until it has saved these chats and made its key. */
async function ready(context: BrowserContext, ...ids: string[]): Promise<Page> {
  const page = await open(context);
  await expect.poll(async () => { const has = await saved(page); return ids.every((id) => has.includes(id)); }, { timeout: 30_000 }).toBe(true);
  await expect.poll(() => page.evaluate(() => localStorage.getItem('test-key'))).not.toBeNull();
  return page;
}

function seal(key: string, words: Words): string {
  const nonce = randomBytes(12), cipher = createCipheriv('aes-256-gcm', Buffer.from(key, 'hex'), nonce);
  cipher.setAAD(Buffer.from('noyce-push-v1'));
  return Buffer.concat([nonce, cipher.update(JSON.stringify(words)), cipher.final(), cipher.getAuthTag()]).toString('base64');
}
let turn = 1;
/** An agent on `desk` finishes; answers the notification as that computer sends it. */
async function finishes(desk: Daemon, desktop: string, chat: string, text: string, cutAt = text.length) {
  turn += 1;
  await appendFile(logOf(desk.home, chat), line(chat, turn, 'assistant', text, Date.now()));
  const id = await idOf(desk, chat);
  await expect.poll(async () => (await lastSaid(desk, id)).content, { timeout: 20_000 }).toBe(text);
  const event = await lastSaid(desk, id);
  return { id, url: `/console#/chat/${encodeURIComponent(id)}${old ? '' : `/${desktop}`}`, words: { title: 'Shop', body: 'Done.', desktop, chat: id, message: { id: event.event_id, agent: 'claude-code', at: event.created_at, text: text.slice(0, cutAt), cut: cutAt < text.length } } satisfies Words };
}
const arrives = async (page: Page, words: Words) => {
  const key = await page.evaluate(() => localStorage.getItem('test-key')!);
  await page.evaluate(([sealed, chat]) => (window as unknown as { app: App }).app.came(sealed, chat), [seal(key, words), words.chat]);
};
const tap = (page: Page, url: string) => page.evaluate((it) => (window as unknown as { app: App }).app.tap(it), url);
const hide = (page: Page, hidden: boolean) => page.evaluate((it) => {
  Object.defineProperty(document, 'hidden', { configurable: true, get: () => it });
  Object.defineProperty(document, 'visibilityState', { configurable: true, get: () => (it ? 'hidden' : 'visible') });
  document.dispatchEvent(new Event('visibilitychange'));
}, hidden);
const reply = (page: Page, text: string) => page.locator('.reply').filter({ hasText: text });
const host = (page: Page) => page.evaluate(() => localStorage.getItem('noyce-active-host'));
const shot = async (page: Page, name: string) => { if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/${name}.png` }); };

test.describe('over a slow link', () => {
  test.skip(!measure, 'a measurement');
  for (const how of ['ended', 'in the background', 'on screen'] as const) test(`from the tap to the message, app ${how}`, async ({ context }) => {
    test.setTimeout(150_000);
    await phone(context);
    let page = await ready(context, await idOf(laptop, CARTS));
    const took: number[] = [];
    for (let round = 0; round < 3; round++) {
      if (how === 'on screen') await page.evaluate(() => { location.hash = '#/home'; });
      const text = `Measured ${how} ${round}.`;
      if (how === 'in the background') { await hide(page, true); cloud.cut(true); }
      if (how === 'ended') { await page.goto('about:blank'); await page.close(); }
      cloud.slow(400);
      const { url, words } = await finishes(laptop, LAPTOP, CARTS, text);
      let from: number;
      if (how === 'ended') {
        // The app writes the box and the tap down before there is a page.
        const helper = await context.newPage();
        await context.route(`${laptop.base}/nothing`, (route) => route.fulfill({ contentType: 'text/html', body: '' }));
        await helper.goto(`${laptop.base}/nothing`);
        await arrives(helper, words);
        await helper.evaluate((it) => localStorage.setItem('test-tap', it), url);
        await helper.close();
        from = Date.now();
        page = await open(context);
      } else {
        await arrives(page, words);
        if (how === 'in the background') cloud.cut(false);
        from = Date.now();
        if (how === 'in the background') await hide(page, false);
        await tap(page, url);
      }
      await expect(reply(page, text)).toBeVisible({ timeout: 40_000 });
      took.push(Date.now() - from);
      cloud.slow(0);
      await expect(page.locator('#link-pill')).toHaveCount(0, { timeout: 40_000 });
    }
    console.log(`[measure] ${old ? 'before' : 'after'}, app ${how}: ${took.join(', ')} ms`);
  });
});

test.describe('a tapped notification', () => {
  test.skip(measure, 'only measuring');

  test('shows its message with the app ended and no link at all; the whole message joins under the eyes', async ({ context }) => {
    test.setTimeout(90_000);
    await phone(context);
    const first = await ready(context, await idOf(laptop, CARTS));
    const key = await first.evaluate(() => localStorage.getItem('test-key')!);
    expect(key).toHaveLength(64);
    cloud.cut(true);
    const whole = Array.from({ length: 60 }, (_, i) => `Line ${i} of what changed in the carts.`).join('\n\n');
    const { url, words } = await finishes(laptop, LAPTOP, CARTS, whole, whole.indexOf('Line 30'));
    await arrives(first, words);
    await first.evaluate((it) => localStorage.setItem('test-tap', it), url);
    await first.close();

    const page = await open(context);
    const said = page.locator(`[data-event-id="${words.message.id}"]`);
    await expect(said).toContainText('Line 29 of what changed');
    await expect(page.getByText('First answer about empty carts.')).toBeAttached();
    await expect(page.getByText('The rest is loading.').or(page.getByText('The rest is on your computer'))).toBeVisible();
    expect(await page.evaluate(() => location.hash)).toBe(`#/chat/${encodeURIComponent(words.chat)}`);
    await shot(page, 'cut');
    const line29 = said.getByText('Line 29 of what changed');
    const before = (await line29.boundingBox())!.y;
    cloud.cut(false);
    await expect(said).toContainText('Line 59 of what changed', { timeout: 40_000 });
    await expect(said).toHaveCount(1);
    await expect(page.getByText('The rest is')).toHaveCount(0);
    expect(Math.abs((await line29.boundingBox())!.y - before)).toBeLessThan(24);
  });

  test('shows its message in the background and on screen while the link is down', async ({ context }) => {
    test.setTimeout(90_000);
    await phone(context);
    const page = await ready(context, await idOf(laptop, CARTS), await idOf(laptop, PRICES));
    try {
      cloud.cut(true);
      await hide(page, true);
      const one = await finishes(laptop, LAPTOP, CARTS, 'The carts are done.');
      await arrives(page, one.words);
      await hide(page, false);
      await tap(page, one.url);
      await expect(reply(page, 'The carts are done.')).toBeVisible();
      // Another chat, with this one on screen; then this one again.
      const two = await finishes(laptop, LAPTOP, PRICES, 'The prices are done.');
      await arrives(page, two.words);
      await tap(page, two.url);
      await expect(reply(page, 'The prices are done.')).toBeVisible();
      const three = await finishes(laptop, LAPTOP, PRICES, 'And the taxes.');
      await arrives(page, three.words);
      await page.evaluate((it) => (window as unknown as { noyceWake(url: string): void }).noyceWake(it), three.url);
      await expect(reply(page, 'And the taxes.')).toBeVisible();
    } finally { cloud.cut(false); }
    await expect(page.locator('#link-pill')).toHaveCount(0, { timeout: 40_000 });
    await expect(reply(page, 'The prices are done.')).toHaveCount(1);
    await expect(reply(page, 'And the taxes.')).toHaveCount(1);
  });

  test('opens on the computer it is on, both ways, and typed text stays where it was', async ({ context }) => {
    test.setTimeout(120_000);
    await phone(context);
    const page = await ready(context, await idOf(laptop, CARTS));
    const here = await finishes(laptop, LAPTOP, CARTS, 'Back on the laptop.');
    const there = await finishes(tower, TOWER, NIGHT, 'The night build is green.');
    await tap(page, here.url);
    await expect(reply(page, 'Back on the laptop.')).toBeVisible({ timeout: 20_000 });
    // Where the message box keeps unsent text; these chats run in a terminal, so they show no box.
    const typed = () => page.evaluate((id) => localStorage.getItem(`noyce-draft:${id}`), here.id);
    await page.evaluate((id) => localStorage.setItem(`noyce-draft:${id}`, 'Half a thought'), here.id);
    await tap(page, there.url);
    await expect(page.getByText('Switched to Tower')).toBeVisible({ timeout: 20_000 });
    await shot(page, 'switched');
    await expect(reply(page, 'The night build is green.')).toBeVisible({ timeout: 30_000 });
    expect(await host(page)).toBe(TOWER);
    // Home never came between: the way back from the chat leads to the chat before.
    expect(await page.evaluate(() => location.hash)).toBe(`#/chat/${encodeURIComponent(there.id)}`);

    await tap(page, here.url);
    await expect(page.getByText('Switched to Laptop')).toBeVisible({ timeout: 20_000 });
    await expect(reply(page, 'Back on the laptop.')).toBeVisible({ timeout: 30_000 });
    expect(await typed()).toBe('Half a thought');

    // One that is about no chat, such as a limit of that computer.
    await tap(page, `/console#/home//${TOWER}`);
    await expect.poll(() => host(page), { timeout: 20_000 }).toBe(TOWER);
    expect(await page.evaluate(() => location.hash)).toBe('#/home');
    await expect(page.getByRole('navigation', { name: 'Projects and chats' })).toBeVisible();
  });

  test('from a computer that does not say which one it is: the saved copy tells', async ({ context }) => {
    test.setTimeout(120_000);
    await phone(context, TOWER);
    const night = await idOf(tower, NIGHT), carts = await idOf(laptop, CARTS);
    const page = await ready(context, night);
    await page.evaluate((it) => { location.hash = `#/home//${it}`; }, LAPTOP);
    await expect.poll(async () => (await saved(page)).includes(carts), { timeout: 40_000 }).toBe(true);
    expect(await host(page)).toBe(LAPTOP);
    await tap(page, `/console#/chat/${encodeURIComponent(night)}`);
    await expect(page.getByText('Switched to Tower')).toBeVisible({ timeout: 20_000 });
    await expect(reply(page, 'First answer about nightly build.')).toBeVisible({ timeout: 20_000 });
    // Nobody has this one: today's words, on the same computer.
    await tap(page, '/console#/chat/nobody');
    await expect(page.getByText('This chat is not on this computer')).toBeVisible({ timeout: 40_000 });
    expect(await host(page)).toBe(TOWER);
  });

  test('from a computer that has not accepted this phone: that is said; and Jake opens Jake', async ({ context }) => {
    test.setTimeout(60_000);
    const den = await startComputer(cloud, DEN, 'Den', { seedWith: chats([OLD, 'old den']) });
    try {
      await api(den, 'remote/toggle', { enabled: true });
      await phone(context);
      const page = await ready(context, await idOf(laptop, CARTS));
      await tap(page, '/console#/jake');
      await expect.poll(() => page.evaluate(() => location.hash)).toBe('#/jake');
      expect(await host(page)).toBe(LAPTOP);
      await tap(page, `/console#/chat/never-seen/${DEN}`);
      await expect(page.getByText('Den has not accepted this device yet')).toBeVisible({ timeout: 30_000 });
      await expect(page.getByText('not on this computer')).toHaveCount(0);
      await shot(page, 'not-accepted');
    } finally { await den.stop(); }
  });

  test('from a computer that is off: the message, and that it does not answer', async ({ context }) => {
    test.setTimeout(150_000);
    await phone(context);
    const page = await ready(context, await idOf(laptop, CARTS));
    const gone = await finishes(shed, SHED, OLD, 'The shed is tidy.');
    await arrives(page, gone.words);
    await shed.stop();
    await tap(page, gone.url);
    await expect(reply(page, 'The shed is tidy.')).toBeVisible({ timeout: 10_000 });
    expect(await host(page)).toBe(SHED);
    await expect(page.getByText('Shed is not answering. This is what is saved here.')).toBeVisible({ timeout: 90_000 });
    await expect(page.getByText('not on this computer')).toHaveCount(0);
    await expect(reply(page, 'The shed is tidy.')).toBeVisible();
    await shot(page, 'off');

    // Then it is taken out of the account; its next notification was still on the way.
    await page.evaluate((it) => { location.hash = `#/home//${it}`; }, LAPTOP);
    await expect.poll(() => host(page), { timeout: 20_000 }).toBe(LAPTOP);
    await fetch(`http://${cloud.url}/rest/v1/spawnt_desktops?id=eq.${SHED}`, { method: 'DELETE' });
    await page.waitForTimeout(2500);
    await tap(page, `/console#/chat/never-saved/${'f'.repeat(32)}`);
    await expect(page.getByText('This computer is not in your account')).toBeVisible({ timeout: 20_000 });
    expect(await host(page)).toBe(LAPTOP);
    await shot(page, 'gone');
    await page.getByRole('main').getByRole('button', { name: 'Back to Home' }).click();
    await expect(page.getByText('This computer is not in your account')).toHaveCount(0);
  });
});
