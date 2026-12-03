import path from 'node:path';
import { startDaemon, type Daemon } from './daemon';
import { seedDemo } from './demo-data';
import { test as base, expect } from './fixtures';

// The shared fixtures are fully redacted, so this spec seeds the readable demo chats instead.
const test = base.extend<object, { daemon: Daemon }>({
  daemon: [
    async ({}, use) => {
      const daemon = await startDaemon({ seedWith: seedDemo });
      await use(daemon);
      await daemon.stop();
    },
    { scope: 'worker' },
  ],
});

test.beforeEach(async ({ page }) => {
  await page.route('**/app/app.js', (route) =>
    route.fulfill({
      path: path.resolve(__dirname, '../../crates/daemon/src/app-ui.js'),
      contentType: 'text/javascript',
    }),
  );
  await page.route('**/app/app.css', (route) =>
    route.fulfill({
      path: path.resolve(__dirname, '../app-ui/app.css'),
      contentType: 'text/css',
    }),
  );
});

test('Messages search finds seeded chat history, filters by agent, and jumps to the message', async ({ page, openApp }) => {
  await openApp();

  // Open Search from the header button and switch to Messages mode.
  await page.getByRole('button', { name: 'Search', exact: true }).click();
  await page.getByRole('tab', { name: 'Messages', exact: true }).click();

  const input = page.getByRole('textbox', { name: 'Search messages' });
  await expect(input).toBeVisible();

  // Search for a word present in the seeded fixtures.
  await input.fill('retry');
  const firstHit = page.locator('.search-hit').first();
  await expect(firstHit).toBeVisible({ timeout: 5000 });
  await expect(firstHit.locator('mark.search-mark').first()).toBeVisible();

  // Filter chips toggle cleanly.
  await page.getByRole('button', { name: 'Claude', exact: true }).click();
  await expect(page.getByRole('button', { name: 'Claude', exact: true })).toHaveAttribute('aria-pressed', 'true');
  await expect(page.locator('.search-hit').first()).toBeVisible();
  await page.getByRole('button', { name: 'All agents', exact: true }).click();

  // Opening a hit closes Search and navigates into the chat.
  await firstHit.click();
  await expect(page.getByRole('dialog', { name: 'Search messages' })).toBeHidden();
  await expect(page.locator('.chat-scroll')).toBeVisible();
  await expect(page.locator('.msg-focus')).toBeVisible();
});

test('Sidebar chat search still matches message text without raw highlight tags', async ({ page, openApp }) => {
  await openApp();
  await page.getByRole('button', { name: 'Filter and sort chats' }).click();
  await page.getByRole('searchbox', { name: 'Search chats' }).fill('retry');
  const hit = page.locator('.sidebar .hit').first();
  await expect(hit).toBeVisible({ timeout: 5000 });
  await expect(hit).not.toContainText('<mark>');
});

test('Messages search opens as a full-screen sheet on a 390px phone viewport', async ({ page, openApp }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await openApp();

  await page.getByRole('button', { name: 'Search', exact: true }).click();
  await page.getByRole('tab', { name: 'Messages', exact: true }).click();

  const dialog = page.getByRole('dialog', { name: 'Search messages' });
  await expect(dialog).toBeVisible();
  const box = await dialog.boundingBox();
  expect(box).not.toBeNull();
  expect(box!.width).toBeGreaterThanOrEqual(388);
  expect(box!.height).toBeGreaterThanOrEqual(840);
  for (const name of ['Claude', 'All agents']) {
    expect((await page.getByRole('button', { name, exact: true }).boundingBox())!.height).toBeGreaterThanOrEqual(44);
  }
});
