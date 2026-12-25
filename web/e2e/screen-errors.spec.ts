// A drawing error stays where it happened: the message, the screen or, at worst, the app, each with
// a way on. It is noted in this computer's log without a word of the chat.
import { readFile } from 'node:fs/promises';
import path from 'node:path';
import type { Page, Route } from '@playwright/test';
import { startDaemon } from './daemon';
import { expect, test } from './fixtures';

const SECRET = 'the secret plan';

test.beforeEach(async ({ page }) => {
  const bundle = process.env.NOYCE_E2E_APP_UI;
  if (bundle) await page.route(/\/app\/app\.js$/, async (route) => route.fulfill({ body: await readFile(bundle), contentType: 'text/javascript; charset=utf-8' }));
});

const firstChat = (page: Page) => page.getByRole('navigation', { name: 'Projects and chats' }).locator('.chat-row').first();

/** Changes the messages the daemon answers with, until `mend` is called. */
async function changeMessages(page: Page, change: (events: Record<string, unknown>[]) => unknown[]) {
  let broken = true;
  await page.route(/\/api\/v1\/sessions\/[^/]+\/chat\?/, async (route: Route) => {
    const response = await route.fetch();
    await route.fulfill({ response, json: broken ? change(await response.json() as Record<string, unknown>[]) : await response.json() });
  });
  return { mend: () => { broken = false; } };
}

test('one message that cannot be drawn shows as plain text, and the others as usual', async ({ page }) => {
  const daemon = await startDaemon();
  try {
    // The drawing of one message's time fails, and says a word of the chat.
    await page.addInitScript((secret) => {
      const real = Date.prototype.toLocaleString;
      Date.prototype.toLocaleString = function (...args) {
        if (this.getTime() === Date.parse('2026-12-01T10:00:00Z')) throw new TypeError(`no time for ${secret}`);
        return real.apply(this, args as []);
      };
    }, SECRET);
    await changeMessages(page, () => [
      { event_id: 'm1', role: 'user', content: 'What is next?', tool_name: null, created_at: '2026-12-01T09:59:00Z' },
      { event_id: 'm2', role: 'assistant', content: `**Bold** words about ${SECRET}`, tool_name: null, created_at: '2026-12-01T10:00:00Z' },
      { event_id: 'm3', role: 'assistant', content: 'A **later** reply', tool_name: null, created_at: '2026-12-01T10:01:00Z' },
    ]);
    const noted = page.waitForResponse('**/api/v1/support/screen-error');
    await page.goto(`${daemon.consoleUrl}#/`);
    await firstChat(page).click();
    const column = page.locator('.chat-column');
    await expect(column.getByText('This message could not be shown as usual.')).toBeVisible();
    await expect(column.getByLabel('The message as plain text')).toHaveText(`**Bold** words about ${SECRET}`);
    await expect(column.locator('.reply strong')).toHaveText('later');
    await expect(column.getByText('What is next?')).toBeVisible();

    const response = await noted;
    expect(response.status()).toBe(200);
    expect(response.request().postData()).not.toContain('secret');
    const log = await readFile(path.join(daemon.home, 'logs', 'daemon.log'), 'utf8');
    expect(log).toMatch(/console: message could not be drawn: TypeError at .*app\.js:\d+:\d+/);
    expect(log).not.toContain('secret plan');
  } finally {
    await daemon.stop();
  }
});

test('a screen that cannot be drawn leaves the sidebar, and can be tried again, left or reported', async ({ page, openApp }) => {
  // No text at all where a message's text belongs: the whole transcript fails.
  const { mend } = await changeMessages(page, () => [{ event_id: 'm1', role: 'assistant', content: { not: 'text' }, tool_name: null, created_at: '2026-12-01T10:00:00Z' }]);
  await openApp('#/');
  await firstChat(page).click();
  const failed = page.getByRole('alert').filter({ hasText: 'Noyce could not show this screen.' });
  await expect(failed).toBeVisible();
  await expect(firstChat(page)).toBeVisible();

  await failed.getByRole('button', { name: 'Report a problem' }).click();
  await expect(page.getByRole('heading', { level: 1, name: 'Report a problem' })).toBeVisible();
  await page.getByRole('button', { name: 'Close settings' }).first().click();

  // Another screen opens as ever, and the chat comes back once its messages are sound.
  await page.getByRole('button', { name: 'Insights', exact: true }).click();
  await expect(failed).toBeHidden();
  await firstChat(page).click();
  await expect(failed).toBeVisible();
  mend();
  await failed.getByRole('button', { name: 'Try again' }).click();
  await expect(failed).toBeHidden();
  await expect(page.locator('.chat-column')).toBeVisible();
});

test('an app that cannot be drawn offers Reload and the report form instead of a blank window', async ({ page, daemon }) => {
  let broken = true;
  await page.route(/\/api\/v1\/sessions\?/, async (route) => {
    const response = await route.fetch();
    const json = await response.json() as { sessions: Record<string, unknown>[] };
    if (broken) for (const row of json.sessions) row.project_name = { not: 'text' };
    await route.fulfill({ response, json });
  });
  await page.goto(`${daemon.consoleUrl}#/`);
  const failed = page.getByRole('heading', { name: 'Noyce could not show this screen' });
  await expect(failed).toBeVisible();
  await page.getByRole('button', { name: 'Report a problem' }).click();
  await expect(page.getByRole('form', { name: 'Report a problem' })).toBeVisible();
  broken = false;
  await page.getByRole('button', { name: 'Reload Noyce' }).click();
  await expect(firstChat(page)).toBeVisible({ timeout: 20_000 });
});
