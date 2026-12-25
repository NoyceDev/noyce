import { readFile } from 'node:fs/promises';
import path from 'node:path';
import { expect, test } from '@playwright/test';
import { componentFixture } from './component-fixture';

let fixture: Awaited<ReturnType<typeof componentFixture>>;
test.beforeAll(async () => { fixture = await componentFixture('fixtures/offline-phone.tsx'); });
test.afterAll(async () => { await fixture?.dispose(); });

test.use({ hasTouch: true, isMobile: true, viewport: { width: 390, height: 844 } });

test('phone (390px): reads saved chats offline with disabled composer, missing attachment notice, and Security clear controls', async ({ page }) => {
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
      body: '<!doctype html><html><head><meta name="viewport" content="width=device-width, initial-scale=1"><script>window.process={env:{}};</script><link rel="stylesheet" href="/app.css"></head><body><div id="root"></div><script src="/fixture.js"></script></body></html>',
    });
  });

  page.on('pageerror', (err) => console.log('PAGEERROR:', err.message));
  page.on('console', (msg) => { if (msg.type() === 'error') console.log('CONSOLE ERROR:', msg.text()); });
  await page.goto('https://offline-phone.test/');

  // Open Chats tab on phone and select the Claude Code chat while online so it is saved encrypted locally.
  await page.getByRole('navigation', { name: 'Main' }).getByRole('button', { name: 'Chats' }).click();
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

  // Desktop goes offline: one word, the reason when pressed, and composer disabled.
  await link('offline');
  await expect(pill).toHaveText('Offline');
  if (process.env.JAKE_SHOTS) await page.screenshot({ path: `${process.env.JAKE_SHOTS}/link-offline.png` });
  expect((await pill.boundingBox())!.height).toBeLessThan(28);
  await pill.click();
  await expect(page.locator('.link-why')).toContainText('Your desktop is offline.');
  if (process.env.JAKE_SHOTS) await page.screenshot({ path: `${process.env.JAKE_SHOTS}/link-why.png` });
  await pill.click();
  await expect(page.locator('.link-why')).toHaveCount(0);
  await expect(page.locator('#composer-input')).toBeDisabled();
  await expect(page.getByRole('button', { name: 'Send' })).toBeDisabled();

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
  await page.locator('.titlebar').getByRole('button', { name: /^(Show sidebar|Back to chats)$/ }).click();
  await page.getByRole('navigation', { name: 'Projects and chats' }).getByRole('button', { name: 'Settings' }).click();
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
