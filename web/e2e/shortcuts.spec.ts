import path from 'node:path';
import type { Page } from '@playwright/test';
import { AxeBuilder, test, expect } from './fixtures';

// Settings > Keyboard: every shortcut in one list, changed by pressing the new keys, put back one
// at a time or all at once, with clashes and kept keys said.

test.use({ claudeInstalled: true });

test.beforeEach(async ({ page }) => {
  await page.route('**/app/app.js', (route) => route.fulfill({ path: path.resolve(__dirname, '../../crates/daemon/src/app-ui.js'), contentType: 'text/javascript' }));
  await page.route('**/app/app.css', (route) => route.fulfill({ path: path.resolve(__dirname, '../app-ui/app.css'), contentType: 'text/css' }));
});

async function keyboard(page: Page, openApp: (hash?: string) => Promise<void>) {
  await openApp('#settings');
  const dialog = page.getByRole('dialog');
  await dialog.getByRole('navigation', { name: 'Settings sections' }).getByRole('button', { name: 'Keyboard', exact: true }).click();
  return dialog;
}
const palette = (page: Page) => page.getByRole('dialog').filter({ has: page.locator('#search-results') });
const row = (page: Page, name: string) => page.locator('.set-row').filter({ has: page.getByRole('button', { name: `Change the keys for ${name}` }) });

test('a shortcut is changed, clashes and kept keys are said, and all go back', async ({ page, openApp }) => {
  const settings = await keyboard(page, openApp);
  await expect(row(page, 'Search chats').locator('kbd')).toHaveText('Ctrl+K');

  // Pressing the keys while one is read runs nothing.
  await settings.getByRole('button', { name: 'Change the keys for Search chats' }).click();
  await page.keyboard.press('Control+p');
  await expect(row(page, 'Search chats').locator('kbd')).toHaveText('Ctrl+P');
  await expect(palette(page)).toHaveCount(0);
  await expect(row(page, 'Search chats')).toContainText('Also used by Quick open.');
  await expect(row(page, 'Quick open')).toContainText('Also used by Search chats.');

  await settings.getByRole('button', { name: 'Change the keys for Search chats' }).click();
  await page.keyboard.press('Control+j');
  await expect(row(page, 'Search chats').locator('kbd')).toHaveText('Ctrl+J');

  await settings.getByRole('button', { name: 'Change the keys for Command search' }).click();
  await page.keyboard.press('Control+t');
  await expect(row(page, 'Command search')).toContainText('Your browser keeps Ctrl+T');

  // Escape leaves it, and does not close Settings.
  await settings.getByRole('button', { name: 'Change the keys for Quick open' }).click();
  await page.keyboard.press('Escape');
  await expect(settings).toBeVisible();
  await expect(row(page, 'Quick open').locator('kbd')).toHaveText('Ctrl+P');

  // A key that is pressed while typing needs a modifier.
  await settings.getByRole('button', { name: 'Change the keys for Send now' }).click();
  await page.keyboard.press('q');
  await expect(settings.getByRole('status').filter({ hasText: 'needs Ctrl' })).toHaveCount(1);
  await page.keyboard.press('Escape');

  expect((await new AxeBuilder({ page }).include('.settings').withTags(['wcag2a', 'wcag2aa']).analyze()).violations).toEqual([]);

  // Kept after a reload, and the app answers to them.
  await page.reload();
  await expect(page.locator('.app')).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(page.getByRole('dialog')).toHaveCount(0);
  await page.keyboard.press('Control+k');
  await expect(palette(page)).toHaveCount(0);
  await page.keyboard.press('Control+j');
  await expect(palette(page)).toBeVisible();
  await page.keyboard.press('Escape');

  const again = await keyboard(page, openApp);
  await again.getByRole('button', { name: 'Put back the default keys for Search chats' }).click();
  await expect(row(page, 'Search chats').locator('kbd')).toHaveText('Ctrl+K');
  await again.getByRole('button', { name: 'Reset all' }).click();
  await expect(row(page, 'Command search').locator('kbd')).toHaveText('Ctrl+Shift+P');
  await again.getByRole('button', { name: 'Undo' }).click();
  await expect(row(page, 'Command search').locator('kbd')).toHaveText('Ctrl+T');
});

test('a key without a modifier stays with the text box, and the command search shows the keys', async ({ page, openApp }) => {
  const settings = await keyboard(page, openApp);
  await settings.getByRole('button', { name: 'Change the keys for Quick open' }).click();
  await page.keyboard.press('q');
  await expect(row(page, 'Quick open').locator('kbd')).toHaveText('Q');
  await page.keyboard.press('Escape');
  await expect(page.getByRole('dialog')).toHaveCount(0);

  await page.getByRole('button', { name: 'New chat', exact: true }).first().click();
  const box = page.locator('.composer textarea').first();
  await box.click();
  await page.keyboard.type('quick');
  await expect(box).toHaveValue('quick');
  await expect(palette(page)).toHaveCount(0);

  await page.locator('.chat-row').first().click();
  await page.locator('.chat-scroll').click({ position: { x: 20, y: 20 } });
  await page.keyboard.press('q');
  await expect(palette(page)).toBeVisible();
  await page.keyboard.press('Escape');

  await page.keyboard.press('Control+Shift+P');
  await expect(palette(page).getByRole('option', { name: /Find in chat/ }).locator('kbd')).toHaveText('Ctrl+F');
  await palette(page).getByRole('option', { name: /Keyboard shortcuts/ }).click();
  await expect(page.getByRole('heading', { level: 1, name: 'Keyboard' })).toBeVisible();
});

test('the list works on a narrow phone screen', async ({ page, openApp }) => {
  await page.setViewportSize({ width: 320, height: 700 });
  await openApp('#settings');
  const dialog = page.getByRole('dialog');
  await dialog.getByRole('button', { name: 'Keyboard', exact: true }).click();
  await expect(dialog.getByRole('button', { name: 'Change the keys for Search chats' })).toBeVisible();
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(320);
});
