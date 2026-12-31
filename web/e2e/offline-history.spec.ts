import { readFile } from 'node:fs/promises';
import path from 'node:path';
import { expect, test, type Page } from '@playwright/test';
import { componentFixture } from './component-fixture';

let fixture: Awaited<ReturnType<typeof componentFixture>>;
test.beforeAll(async () => { fixture = await componentFixture('fixtures/offline-phone.tsx'); });
test.afterAll(async () => { await fixture?.dispose(); });

test.use({ hasTouch: true, isMobile: true, viewport: { width: 390, height: 844 } });

async function serve(page: Page) {
  await page.route('https://offline-phone.test/**', async (route) => {
    const pathname = new URL(route.request().url()).pathname;
    if (pathname === '/fixture.js') {
      return readFile(fixture.script, 'utf8').then((body) =>
        route.fulfill({ status: 200, contentType: 'application/javascript', body }));
    }
    if (pathname === '/app.css') {
      const css = await readFile(path.resolve(__dirname, '../app-ui/app.css'), 'utf8');
      return route.fulfill({ status: 200, contentType: 'text/css', body: css });
    }
    return route.fulfill({
      status: 200,
      contentType: 'text/html',
      body: '<!doctype html><html><head><meta name="viewport" content="width=device-width, initial-scale=1"><script>window.process={env:{}};</script><link rel="stylesheet" href="/app.css"><style>#root{height:100%}</style></head><body><div id="root"></div><script src="/fixture.js"></script></body></html>',
    });
  });
}

test('phone (390px): reads saved chats offline with a composer that keeps messages, missing attachment notice, and Security clear controls', async ({ page }) => {
  await serve(page);

  page.on('pageerror', (err) => console.log('PAGEERROR:', err.message));
  page.on('console', (msg) => { if (msg.type() === 'error') console.log('CONSOLE ERROR:', msg.text()); });
  await page.goto('https://offline-phone.test/');

  // Open Chats tab on phone and select the Claude Code chat while online so it is saved encrypted locally.
  await page.getByRole('navigation', { name: 'Main' }).getByRole('button', { name: 'Home' }).click();
  await page.getByRole('navigation', { name: 'Projects and chats' }).getByRole('button', { name: /Fix auth token refresh/ }).click();

  await expect(page.locator('.md')).toContainText('I checked the token refresh flow and fixed the race.');
  await expect(page.locator('.attach-thumb img')).toBeVisible();

  const link = (state: string) => page.evaluate((s) => {
    (window as unknown as { __setOfflineLinkState: (s: string) => void }).__setOfflineLinkState(s);
  }, state);

  // A link that is coming back: nothing is said at first, then a small pill; the box works as ever.
  await link('connecting');
  await page.locator('#composer-input').fill('Keep this');
  await expect(page.getByRole('button', { name: 'Send' })).toBeEnabled();
  await expect(page.locator('.link-pill')).toHaveCount(0);
  const pill = page.locator('.link-pill-word');
  await expect(pill).toHaveText('Connecting');
  await link('ready');
  await expect(pill).toHaveCount(0);
  await expect(page.locator('#composer-input')).toHaveValue('Keep this');

  // Signed out and in again without a reload: the app stays up.
  await link('signed-out');
  await expect(page.locator('#composer-input')).toHaveCount(0);
  await expect(page.locator('.app')).toBeVisible();
  await link('ready');
  await expect(page.locator('#composer-input')).toBeVisible();

  // Desktop goes offline: one word, the reason when pressed, and a composer that says its messages wait.
  await link('offline');
  await expect(pill).toHaveText('Offline');
  if (process.env.JAKE_SHOTS) await page.screenshot({ path: `${process.env.JAKE_SHOTS}/link-offline.png` });
  expect((await pill.boundingBox())!.height).toBeLessThan(28);
  await pill.click();
  await expect(page.locator('.link-why')).toContainText('Your desktop is offline.');
  if (process.env.JAKE_SHOTS) await page.screenshot({ path: `${process.env.JAKE_SHOTS}/link-why.png` });
  await pill.click();
  await expect(page.locator('.link-why')).toHaveCount(0);
  await expect(page.locator('#composer-input')).toBeEnabled();
  await page.locator('#composer-input').fill('');
  await expect(page.locator('#composer-input')).toHaveAttribute('placeholder', 'Offline. Messages wait here for your computer');

  // Older messages notice explains desktop is needed when offline.
  await expect(page.locator('.older-note')).toContainText('Earlier messages are on your desktop.');

  // Cached attachment stays visible; uncached attachment shows placeholder and desktop notice on tap.
  await expect(page.locator('.attach-thumb img')).toBeVisible();
  const uncachedChip = page.locator('.attach-chip', { hasText: 'uncached.log' });
  await expect(uncachedChip).toBeVisible();
  await uncachedChip.click();
  await expect(page.locator('.attachments .error')).toContainText('Connect to your desktop to view this attachment.');

  // No horizontal overflow on 390px phone.
  const overflow = await page.evaluate(() => document.documentElement.scrollWidth > document.documentElement.clientWidth);
  expect(overflow).toBe(false);

  // Open Settings -> Security to verify toggle (on by default), storage used, and Clear saved chats.
  await page.locator('.titlebar').getByRole('button', { name: 'Back to Home' }).click();
  await page.getByRole('navigation', { name: 'Main' }).getByRole('button', { name: 'Settings' }).click();
  const dialog = page.getByRole('dialog');
  await dialog.getByRole('button', { name: 'Security' }).click();

  if (process.env.JAKE_SHOTS) await page.screenshot({ path: `${process.env.JAKE_SHOTS}/security.png` });
  const toggle = dialog.getByRole('switch', { name: 'Save chats on this device' });
  await expect(toggle).toHaveAttribute('aria-checked', 'true');
  await expect(dialog).toContainText('1 chat (');
  await expect(dialog).toContainText('In use');

  const clearBtn = dialog.getByRole('button', { name: 'Clear saved chats' });
  await expect(clearBtn).toBeEnabled();
  await clearBtn.click();
  // It asks first; Cancel keeps them.
  const ask = page.getByRole('alertdialog', { name: 'Clear every saved chat?' });
  await ask.getByRole('button', { name: 'Cancel' }).click();
  await expect(dialog).toContainText('1 chat (');
  await clearBtn.click();
  if (process.env.JAKE_SHOTS) { await page.waitForTimeout(600); await page.screenshot({ path: `${process.env.JAKE_SHOTS}/security-ask.png` }); }
  await ask.getByRole('button', { name: 'Clear all' }).click();

  await expect(dialog).toContainText('0 chats (0 bytes)');
  await expect(clearBtn).toBeDisabled();
});

type Fixture = { got: string[]; refuse: Record<string, unknown> | null; clock: number; asks: boolean };
const set = (page: Page, change: Partial<Fixture>) => page.evaluate((it) => { Object.assign((window as unknown as { __source: Fixture }).__source, it); }, change);
const got = (page: Page) => page.evaluate(() => (window as unknown as { __source: Fixture }).__source.got);

for (const scheme of ['light', 'dark'] as const) {
  test(`phone (320px, ${scheme}): messages written offline wait, can be changed and removed, and go out once in order`, async ({ page }) => {
    await page.setViewportSize({ width: 320, height: 700 });
    await page.emulateMedia({ colorScheme: scheme });
    await serve(page);
    await page.goto('https://offline-phone.test/');
    const link = (state: string) => page.evaluate((s) => { (window as unknown as { __setOfflineLinkState: (s: string) => void }).__setOfflineLinkState(s); }, state);
    const open = async (name: RegExp) => {
      await page.getByRole('navigation', { name: 'Projects and chats' }).getByRole('button', { name }).click();
      await expect(page.locator('#composer-input')).toBeVisible();
    };
    const write = async (text: string) => {
      await page.locator('#composer-input').fill(text);
      await page.getByRole('button', { name: 'Send', exact: true }).click();
      await expect(page.locator('#composer-input')).toHaveValue('');
    };
    await page.getByRole('navigation', { name: 'Main' }).getByRole('button', { name: 'Home' }).click();
    await open(/Fix auth token refresh/);
    await link('offline');
    for (const text of ['one', 'two', 'three']) await write(text);

    const list = page.getByRole('group', { name: 'Messages waiting for your computer' });
    await expect(list).toContainText('3 messages wait on this device for your computer');
    await expect(list.getByText(/^Waiting since \d/)).toHaveCount(3);
    const button = (name: string, nth: number) => list.getByRole('button', { name, exact: true }).nth(nth);
    expect((await button('Edit message: one', 0).boundingBox())!.height).toBeGreaterThanOrEqual(44);
    expect(await page.evaluate(() => document.documentElement.scrollWidth > document.documentElement.clientWidth)).toBe(false);
    if (process.env.JAKE_SHOTS) await page.screenshot({ path: `${process.env.JAKE_SHOTS}/waiting-${scheme}.png` });

    // The keyboard changes one; another is removed.
    await button('Edit message: one', 0).focus();
    await page.keyboard.press('Enter');
    const field = page.getByRole('textbox', { name: 'Edit queued message' });
    await expect(field).toBeFocused();
    await field.fill('one, changed');
    await page.keyboard.press('Control+Enter');
    await expect(field).toHaveCount(0);
    await expect(list).toContainText('one, changed');
    await list.locator('.queued', { hasText: 'two' }).getByRole('button', { name: 'Remove message: two', exact: true }).click();
    await expect(list).toContainText('2 messages wait');

    await link('ready');
    await expect(list).toHaveCount(0);
    expect(await got(page)).toEqual(['one, changed', 'three']);

    // A day later it asks; a chat that is no longer shared says so, also when another chat is open.
    await link('offline');
    await write('from yesterday');
    await set(page, { clock: 25 * 60 * 60 * 1000 });
    await link('ready');
    await expect(list).toContainText('Still send it?');
    expect(await got(page)).toHaveLength(2);
    await set(page, { refuse: { code: 'not_shared', message: 'refused' } });
    await button('Send', 0).click();
    await expect(list).toContainText('This chat is no longer shared with this device, so the message was not sent.');
    await page.locator('.titlebar').getByRole('button', { name: 'Back to Home' }).click();
    await open(/Add offline tests/);
    const bar = page.getByRole('region', { name: 'Messages that were not sent' });
    await bar.getByRole('button', { name: 'Show' }).click();
    await expect(bar).toContainText('from yesterday');
    expect(await page.evaluate(() => document.documentElement.scrollWidth > document.documentElement.clientWidth)).toBe(false);
    if (process.env.JAKE_SHOTS) await page.screenshot({ path: `${process.env.JAKE_SHOTS}/waiting-bar-${scheme}.png` });
    await set(page, { refuse: null });
    await bar.getByRole('button', { name: 'Send again' }).click();
    await expect(bar).toHaveCount(0);
    expect(await got(page)).toEqual(['one, changed', 'three', 'from yesterday']);
  });
}

test('phone (320px): a yes written to Jake offline waits and leaves his card open; the card itself fails and says so', async ({ page }) => {
  await page.setViewportSize({ width: 320, height: 700 });
  await serve(page);
  await page.goto('https://offline-phone.test/');
  const link = (state: string) => page.evaluate((s) => { (window as unknown as { __setOfflineLinkState: (s: string) => void }).__setOfflineLinkState(s); }, state);
  await set(page, { asks: true });
  await page.getByRole('navigation', { name: 'Main' }).getByRole('button', { name: 'Jake' }).click();
  const card = page.getByRole('group', { name: 'Jake asks' });
  await expect(card).toContainText('May I push the branch?');

  await link('offline');
  await page.locator('#jake-text').fill('yes');
  await page.locator('#jake-text').press('Enter');
  const list = page.getByRole('group', { name: 'Messages waiting for your computer' });
  await expect(list).toContainText('yes');
  await expect(list.getByText(/^Waiting since \d/)).toBeVisible();
  await card.getByRole('button', { name: 'Yes' }).click();
  await expect(page.locator('.jake-notice')).toContainText('offline');
  await expect(card).toBeVisible();
  expect(await page.evaluate(() => document.documentElement.scrollWidth > document.documentElement.clientWidth)).toBe(false);
  if (process.env.JAKE_SHOTS) await page.screenshot({ path: `${process.env.JAKE_SHOTS}/waiting-jake.png` });

  await link('ready');
  await expect(list).toHaveCount(0);
  await expect(page.getByRole('log', { name: 'Messages' })).toContainText('yes');
  await expect(card).toBeVisible();
  expect(await got(page)).toEqual(['yes']);
});
