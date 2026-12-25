// The copies of the chats around updates: what Settings > About says about them, going back to
// one, and the offer when a newer version of Noyce has changed the chats.
import type { Page } from '@playwright/test';
import { mkdir, writeFile } from 'node:fs/promises';
import path from 'node:path';
import { AxeBuilder, expect, setTheme, test } from './fixtures';

const BEFORE = { name: 'before_2.6.0_30_20261225T140300123Z.db', kind: 'before', version: '2.6.0', made_at: '2026-12-25T14:03:00.123Z', bytes: 812_000_000, readable: true };
const ASIDE = { name: 'aside_2.6.0_31_20261226T140300123Z.db', kind: 'aside', version: '2.6.0', made_at: '2026-12-26T14:03:00.123Z', bytes: 900_000_000, readable: false };

const serve = async (page: Page, over: Record<string, unknown>, asked: unknown[] = []) => {
  await page.route('**/api/v1/update/copies', (route) => route.fulfill({ json: { copies: [ASIDE, BEFORE], bytes: 1_712_000_000, offer: null, back: null, waiting: null, problem: null, ...over } }));
  await page.route('**/api/v1/update/copies/*', (route) => { asked.push([route.request().url().split('/').pop(), route.request().postDataJSON()]); return route.fulfill({ json: { stopping: true } }); });
};

const about = async (page: Page) => {
  await page.getByRole('navigation', { name: 'Projects and chats' }).getByRole('button', { name: 'Settings', exact: true }).click();
  const settings = page.getByRole('dialog');
  await settings.getByRole('button', { name: 'About', exact: true }).click();
  return settings;
};

test('About lists the copies the daemon really has, and deletes one after asking', async ({ page, openApp, daemon }) => {
  const folder = path.join(daemon.home, 'state.db-copies');
  await mkdir(folder, { recursive: true });
  await writeFile(path.join(folder, BEFORE.name), 'x'.repeat(2500));
  await openApp();
  const settings = await about(page);
  await expect(settings.getByText('One copy takes 2.5 KB.')).toBeVisible();
  // This version wrote the database itself: nothing to go back from.
  await expect(page.getByTestId('copy-offer')).toHaveCount(0);
  const row = settings.getByRole('group', { name: /^Copy from/ });
  await expect(row).toContainText('From before the update to Noyce 2.6.0.');
  await row.getByRole('button', { name: 'Delete' }).click();
  const ask = page.getByRole('alertdialog');
  await expect(ask).toContainText('Your chats as they are now stay.');
  await ask.getByRole('button', { name: 'Delete' }).click();
  await expect(row).toHaveCount(0);
  await expect(settings.getByText('There is none yet.')).toBeVisible();
});

test('going back to a copy asks first and says what happens to what is there now', async ({ page, openApp }) => {
  const asked: unknown[] = [];
  await serve(page, {}, asked);
  await openApp();
  const settings = await about(page);
  await expect(settings.getByText('2 copies take 1.7 GB.')).toBeVisible();
  const rows = settings.getByRole('group', { name: /^Copy from/ });
  await expect(rows.first()).toContainText('Only a newer version of Noyce can open it.');
  await expect(rows.first().getByRole('button', { name: 'Go back to it' })).toHaveCount(0);
  await rows.last().getByRole('button', { name: 'Go back to it' }).click();
  const ask = page.getByRole('alertdialog');
  await expect(ask).toContainText('What you have now is kept as a copy beside it.');
  await expect(ask.getByRole('button', { name: 'Cancel' })).toBeFocused();
  await ask.getByRole('button', { name: 'Go back' }).click();
  await expect(settings.getByRole('status').filter({ hasText: 'Start it again to finish going back.' })).toBeVisible();
  expect(asked).toEqual([['use', { name: BEFORE.name }]]);
});

test('going back to the version before offers the chats that fit it', async ({ page, openApp }) => {
  const sent: unknown[] = [];
  const status = { state: 'up_to_date', current_version: '2.6.0', available_version: null, auto_update_enabled: true, last_checked_at: new Date().toISOString(), method: 'in_app', back_to: '2.5.2' };
  await serve(page, { back: BEFORE.name });
  await page.route('**/api/v1/update/status', (route) => route.fulfill({ json: status }));
  await page.route('**/api/v1/update/back', (route) => { sent.push(route.request().postDataJSON()); return route.fulfill({ json: { ...status, state: 'ready', available_version: '2.5.2' } }); });
  await openApp();
  const settings = await about(page);
  for (const withChats of [false, true]) {
    await page.reload();
    await about(page);
    await settings.getByRole('button', { name: 'Go back', exact: true }).click();
    const ask = page.getByRole('alertdialog');
    const chats = ask.getByRole('checkbox', { name: /Also go back to my chats and settings from/ });
    await expect(chats).not.toBeChecked();
    if (withChats) await chats.check();
    await ask.getByRole('button', { name: 'Go back' }).click();
    await expect(ask).toHaveCount(0);
  }
  expect(sent).toEqual([{}, { copy: BEFORE.name }]);
});

test('chats that a newer version changed: the copy is offered with its date, and can be declined', async ({ page, openApp }) => {
  const asked: unknown[] = [];
  await serve(page, { offer: BEFORE.name }, asked);
  await openApp();
  const offer = page.getByTestId('copy-offer');
  await expect(offer).toContainText('A newer version of Noyce changed how your chats are stored');
  await expect(offer).toContainText('2026');
  for (const theme of ['light', 'dark']) {
    await setTheme(page, theme);
    expect((await new AxeBuilder({ page }).include('[data-testid="copy-offer"]').analyze()).violations, theme).toEqual([]);
  }
  await offer.getByRole('button', { name: 'Go back to the copy' }).click();
  await page.getByRole('alertdialog').getByRole('button', { name: 'Cancel' }).click();
  expect(asked).toEqual([]);
  await offer.getByRole('button', { name: 'Keep what I have' }).click();
  await expect(offer).toHaveCount(0);
  await page.reload();
  await expect(page.getByRole('navigation', { name: 'Projects and chats' })).toBeVisible();
  await expect(offer).toHaveCount(0);
});

test('a copy that could not be used is said, and everything fits a narrow window', async ({ page, openApp }) => {
  await page.setViewportSize({ width: 320, height: 640 });
  await serve(page, { offer: BEFORE.name, problem: 'Noyce needs 1.2 GB of free room to keep a copy of your chats, and 300 MB is free. Nothing was changed.' });
  await openApp();
  const offer = page.getByTestId('copy-offer');
  await expect(offer).toContainText('your chats are as they were. Noyce needs 1.2 GB');
  for (const button of await offer.getByRole('button').all()) expect((await button.boundingBox())!.height).toBeGreaterThanOrEqual(44);
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(320);
});

test('deleting a chat says that copies still hold it, and says nothing when none does', async ({ page, openApp }) => {
  let copies = 2;
  const asked: unknown[] = [];
  await page.route('**/api/v1/command', (route) => {
    const body = route.request().postDataJSON?.() ?? {};
    if (body.type !== 'chat_copies') return route.continue();
    asked.push(body.session_ids);
    return route.fulfill({ json: { type: 'chat_copies', copies } });
  });
  await openApp();
  const ask = page.getByRole('alertdialog');
  await page.locator('.chat-row').first().hover();
  await page.locator('summary[aria-label^="Actions for"]').first().click();
  for (const words of ['Messages from it are still in 2 copies of your chats, which you can delete in Settings > About.', '']) {
    await page.getByRole('button', { name: 'Delete', exact: true }).click();
    if (words) await expect(ask).toContainText(words);
    else {
      await expect.poll(() => asked.length).toBeGreaterThan(1);
      await expect(ask).not.toContainText('copies of your chats');
    }
    await ask.getByRole('button', { name: 'Cancel' }).click();
    copies = 0;
  }
  expect(asked[0]).toHaveLength(1);
});
