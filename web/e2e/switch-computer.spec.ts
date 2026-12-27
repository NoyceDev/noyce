import { readFile } from 'node:fs/promises';
import path from 'node:path';
import { expect, test, type Page } from '@playwright/test';
import { componentFixture } from './component-fixture';

let fixture: Awaited<ReturnType<typeof componentFixture>>;
test.beforeAll(async () => { fixture = await componentFixture('fixtures/offline-phone.tsx'); });
test.afterAll(async () => { await fixture?.dispose(); });

const shot = async (page: Page, name: string) => { if (process.env.JAKE_SHOTS) await page.screenshot({ path: `${process.env.JAKE_SHOTS}/${name}.png` }); };
const link = (page: Page, state: string) => page.evaluate((s) => (window as unknown as { __setOfflineLinkState: (s: string) => void }).__setOfflineLinkState(s), state);
const offer = (page: Page, approved: boolean, off = false) => page.evaluate((more) => (window as unknown as { __offerSwitch: (o: object) => void }).__offerSwitch({ id: 'vm', name: 'flex-pilot-vcn', ...more }), { approved, off });

/** The console over Remote with one chat open. */
async function open(page: Page, phone: boolean, query = '') {
  await page.route('https://switch-computer.test/**', async (route) => {
    const at = new URL(route.request().url()).pathname;
    if (at === '/fixture.js') return route.fulfill({ contentType: 'application/javascript', body: await readFile(fixture.script, 'utf8') });
    if (at === '/app.css') return route.fulfill({ contentType: 'text/css', body: await readFile(path.resolve(__dirname, '../app-ui/app.css'), 'utf8') });
    return route.fulfill({ contentType: 'text/html', body: '<!doctype html><html><head><meta name="viewport" content="width=device-width, initial-scale=1"><script>window.process={env:{}};</script><link rel="stylesheet" href="/app.css"><style>#root{height:100%}</style></head><body><div id="root"></div><script src="/fixture.js"></script></body></html>' });
  });
  await page.goto(`https://switch-computer.test/${query}`);
  if (phone) await page.getByRole('navigation', { name: 'Main' }).getByRole('button', { name: 'Home' }).click();
  await openChat(page, /Fix auth token refresh/);
}
const openChat = (page: Page, name: RegExp) => page.getByRole('navigation', { name: 'Projects and chats' }).getByRole('button', { name }).click();

test.describe('Home on a phone', () => {
  test.use({ hasTouch: true, isMobile: true, viewport: { width: 390, height: 844 } });

  test('names the computer at the top, and switching there stays on Home', async ({ page }) => {
    await open(page, true, '?computers');
    await page.getByRole('button', { name: 'Back to Home' }).click();
    const home = page.getByRole('navigation', { name: 'Projects and chats' });
    const pill = page.getByTestId('active-host-pill');
    await expect(pill).toContainText('Dev Desktop');
    // The bar is Home's: nothing of the chat below it, so the computer's name has room.
    const bar = page.locator('.titlebar');
    await expect(bar).not.toContainText('Fix auth token refresh');
    await expect(bar.getByRole('button', { name: 'Show overview' })).toHaveCount(0);
    expect(await pill.getByRole('combobox').locator('span').first().evaluate((it) => it.scrollWidth - it.clientWidth)).toBeLessThanOrEqual(0);
    await shot(page, 'home-computer');
    await pill.getByRole('combobox').click();
    await page.getByRole('option', { name: /flex-pilot-vcn/ }).click();
    await expect(pill).toContainText('flex-pilot-vcn');
    await expect(home).toBeVisible();
    await expect(page.locator('#composer-input')).toBeHidden();
  });
});

for (const phone of [true, false]) {
  test.describe(phone ? 'phone' : 'desktop', () => {
    test.use(phone ? { hasTouch: true, isMobile: true, viewport: { width: 390, height: 844 } } : { viewport: { width: 1280, height: 800 } });

    test('a silent computer: the question waits for a pause in typing, and typed text is there after switching and coming back', async ({ page }) => {
      await open(page, phone);
      const box = page.locator('#composer-input');
      const ask = page.getByRole('alertdialog', { name: 'Dev Desktop is not answering. Switch to flex-pilot-vcn?' });
      await link(page, 'connecting');
      await box.fill('Half a thou');
      await offer(page, true);
      // Typing goes on past the moment the question came up, and every key lands in the message.
      for (const key of 'ght, kept') { await box.press(key === ' ' ? 'Space' : key); await page.waitForTimeout(250); await expect(ask).toHaveCount(0); }
      await expect(box).toHaveValue('Half a thought, kept');
      await expect(ask).toBeVisible();
      await expect(ask).toContainText('Chats on Dev Desktop stay there, and so does what you have typed in them.');
      await expect(ask).not.toContainText('has not accepted');
      await expect(ask.getByRole('button', { name: 'Keep waiting' })).toBeFocused();
      await shot(page, `switch-${phone ? 'phone' : 'desktop'}`);

      await ask.getByRole('button', { name: 'Keep waiting' }).click();
      await expect(ask).toHaveCount(0);
      await expect(box).toHaveValue('Half a thought, kept');

      await offer(page, true);
      await ask.getByRole('button', { name: 'Switch' }).click();
      await expect(ask).toHaveCount(0);
      await shot(page, `switched-${phone ? 'phone' : 'desktop'}`);
      // The open chat stayed on the other computer: Home, not a page that says the chat may be deleted.
      await expect(page.getByText('This chat is not on this computer.')).toHaveCount(0);
      if (phone) await page.getByRole('navigation', { name: 'Main' }).getByRole('button', { name: 'Home' }).click();
      const list = page.getByRole('navigation', { name: 'Projects and chats' });
      await expect(list.getByRole('button', { name: /Nightly build/ })).toBeVisible();
      await expect(list.getByRole('button', { name: /Fix auth token refresh/ })).toHaveCount(0);

      await page.evaluate(() => (window as unknown as { __selectHost: (id: string) => void }).__selectHost('desk-e2e'));
      await page.reload();
      if (phone) await page.getByRole('navigation', { name: 'Main' }).getByRole('button', { name: 'Home' }).click();
      await openChat(page, /Fix auth token refresh/);
      await expect(box).toHaveValue('Half a thought, kept');
    });

    test('a computer whose Remote is off is said to be off', async ({ page }) => {
      await open(page, phone);
      await link(page, 'offline');
      await offer(page, true, true);
      await expect(page.getByRole('alertdialog', { name: 'Remote is off on Dev Desktop. Switch to flex-pilot-vcn?' })).toBeVisible();
      await expect(page.getByText('is not answering')).toHaveCount(0);
      await shot(page, `switch-off-${phone ? 'phone' : 'desktop'}`);
    });

    test('switching in Settings with a chat open goes to Home', async ({ page }) => {
      await open(page, phone, '?computers');
      await expect(page.locator('#composer-input')).toBeVisible();
      if (phone) await page.locator('.titlebar').getByRole('button', { name: 'Back to Home' }).click();
      await page.getByRole('navigation', { name: phone ? 'Main' : 'Projects and chats' }).getByRole('button', { name: 'Settings' }).click();
      const settings = page.getByRole('dialog');
      await settings.getByRole('button', { name: 'Account', exact: true }).click();
      await settings.locator('.set-row', { hasText: 'flex-pilot-vcn' }).getByRole('button', { name: 'Switch' }).click();
      await expect(settings.locator('.set-row', { hasText: 'flex-pilot-vcn' }).getByText('Active')).toBeAttached();
      await page.keyboard.press('Escape');
      await expect(settings).toHaveCount(0);
      await expect(phone ? page.getByRole('navigation', { name: 'Projects and chats' }) : page.locator('.home')).toBeVisible();
      await expect(page.getByText('This chat is not on this computer.')).toHaveCount(0);
    });

    test('a computer that has not accepted this device is offered with that said, and the question goes when the computer answers', async ({ page }) => {
      await open(page, phone);
      await link(page, 'offline');
      await offer(page, false);
      const ask = page.getByRole('alertdialog', { name: 'Dev Desktop is not answering. Switch to flex-pilot-vcn?' });
      await expect(ask).toContainText('flex-pilot-vcn has not accepted this device yet: someone has to accept it in Noyce there first.');
      await shot(page, `switch-unapproved-${phone ? 'phone' : 'desktop'}`);
      const wide = await page.evaluate(() => document.documentElement.scrollWidth > document.documentElement.clientWidth);
      expect(wide).toBe(false);
      await page.evaluate(() => (window as unknown as { __offerSwitch: (o: null) => void }).__offerSwitch(null));
      await link(page, 'ready');
      await expect(ask).toHaveCount(0);
      await expect(page.locator('#composer-input')).toBeEnabled();
    });
  });
}
