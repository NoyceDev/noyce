import path from 'node:path';
import type { Page } from '@playwright/test';
import { test, expect } from './fixtures';

// Export chat (manual handoff): the icon on the chat toolbar copies or saves the whole chat as
// Markdown. The daemon builds the file; these tests answer `export_chat` themselves so the
// wording, progress, retry and download can be checked without a long seeded history.

test.beforeEach(async ({ page, context }) => {
  await context.grantPermissions(['clipboard-read', 'clipboard-write']);
  await page.route('**/app/app.js', (route) => route.fulfill({ path: path.resolve(__dirname, '../../crates/daemon/src/app-ui.js'), contentType: 'text/javascript' }));
  await page.route('**/app/app.css', (route) => route.fulfill({ path: path.resolve(__dirname, '../app-ui/app.css'), contentType: 'text/css' }));
});

const MARKDOWN = '# Fix flaky cart test\n\n- **Agent:** Codex\n\n## Handoff brief\n\n**Goal (first request):** Find the flaky test.\n\n## Transcript\n\n### You · 2026-12-04 10:00:00 UTC\n\nFind the flaky test.\n';

/** Answers `export_chat` with each reply in turn (the last one repeats); other commands reach the daemon. */
async function answerExports(page: Page, replies: (Record<string, unknown> | 'slow')[]) {
  const seen: Record<string, unknown>[] = [];
  await page.route('**/api/v1/command', async (route) => {
    const body = route.request().postDataJSON() as Record<string, unknown>;
    if (body?.type !== 'export_chat') return route.continue();
    seen.push(body);
    const reply = replies[Math.min(seen.length - 1, replies.length - 1)];
    if (reply === 'slow') await new Promise((resolve) => setTimeout(resolve, 800));
    const json = reply === 'slow'
      ? { type: 'chat_export', session_id: body.session_id, markdown: MARKDOWN, file_name: 'fix-flaky-cart-test-2026-12-04.md', title: 'Fix flaky cart test', messages: 214, tool_steps: 80, omitted: 0, truncated: false, brief_only: body.brief === true }
      : { session_id: body.session_id, ...reply };
    await route.fulfill({ json });
  });
  return seen;
}

async function openExportMenu(page: Page) {
  await page.locator('.chat-row').first().click();
  const toolbar = page.getByRole('region', { name: 'Session Git toolbar' });
  await toolbar.locator('summary[aria-label="Export chat"]').click();
  const menu = toolbar.getByRole('group', { name: 'Export chat options' });
  await expect(menu).toBeVisible();
  return menu;
}

test('Copy as Markdown copies the whole chat and says how much', async ({ page, openApp }) => {
  const seen = await answerExports(page, ['slow']);
  await openApp();
  const menu = await openExportMenu(page);
  await expect(menu.getByRole('button', { name: /Copy as Markdown/ })).toBeVisible();
  await expect(menu.getByRole('button', { name: /Save as Markdown file/ })).toBeVisible();
  await expect(menu.getByRole('button', { name: /Copy handoff brief only/ })).toBeVisible();

  await menu.getByRole('button', { name: /Copy as Markdown/ }).click();
  await expect(menu.getByRole('button', { name: /Exporting\.\.\./ })).toBeVisible();
  await expect(page.getByRole('status').filter({ hasText: 'Copied the whole chat: 214 messages and 80 tool steps.' })).toBeVisible();
  await expect(menu).toBeHidden();
  expect(seen[0]).toMatchObject({ type: 'export_chat', brief: false });
  // The Windows clipboard turns each line break into CRLF when read back; the app writes LF.
  const copied = (await page.evaluate(() => navigator.clipboard.readText())).replace(/\r\n/g, '\n');
  expect(copied).toBe(MARKDOWN);
});

test('Copy handoff brief only asks for the brief', async ({ page, openApp }) => {
  const seen = await answerExports(page, ['slow']);
  await openApp();
  const menu = await openExportMenu(page);
  await menu.getByRole('button', { name: /Copy handoff brief only/ }).click();
  await expect(page.getByRole('status').filter({ hasText: 'Copied the handoff brief.' })).toBeVisible();
  expect(seen[0]).toMatchObject({ type: 'export_chat', brief: true });
});

test('Save as Markdown file downloads a .md named after the chat', async ({ page, openApp }) => {
  await answerExports(page, ['slow']);
  await openApp();
  const menu = await openExportMenu(page);
  const download = page.waitForEvent('download');
  await menu.getByRole('button', { name: /Save as Markdown file/ }).click();
  expect((await download).suggestedFilename()).toBe('fix-flaky-cart-test-2026-12-04.md');
  await expect(page.getByRole('status').filter({ hasText: 'Saved fix-flaky-cart-test-2026-12-04.md' })).toBeVisible();
});

test('a failed export explains what happened and Try again retries', async ({ page, openApp }) => {
  await answerExports(page, [
    { type: 'error', message: "Could not read this chat's history from the local database. Wait a moment and try again. If it keeps failing, restart Noyce." },
    'slow',
  ]);
  await openApp();
  const menu = await openExportMenu(page);
  await menu.getByRole('button', { name: /Copy as Markdown/ }).click();
  const alert = menu.getByRole('alert');
  await expect(alert).toContainText("Could not read this chat's history");
  await alert.getByRole('button', { name: 'Try again' }).click();
  await expect(page.getByRole('status').filter({ hasText: 'Copied the whole chat: 214 messages' })).toBeVisible();
});

test('an older desktop that cannot export says to update', async ({ page, openApp }) => {
  await answerExports(page, [{ type: 'error', message: 'Unsupported remote command' }]);
  await openApp();
  const menu = await openExportMenu(page);
  await menu.getByRole('button', { name: /Copy as Markdown/ }).click();
  await expect(menu.getByRole('alert')).toContainText('Update Noyce on your computer');
});

test('the real daemon exports a fixture chat', async ({ page, openApp }) => {
  await openApp();
  const menu = await openExportMenu(page);
  await menu.getByRole('button', { name: /Copy as Markdown/ }).click();
  await expect(page.getByRole('status').filter({ hasText: /^Copied the (whole )?chat/ })).toBeVisible();
  const copied = await page.evaluate(() => navigator.clipboard.readText());
  expect(copied).toMatch(/^# /);
  expect(copied).toContain('## Handoff brief');
  expect(copied).toContain('## Transcript');
});

test('a routine note after a problem over the box shows, and the problem comes back after it', async ({ page, openApp }) => {
  await answerExports(page, ['slow']);
  // A chat Noyce runs, so it has a message box.
  await page.route(/\/api\/v1\/sessions\?/, async (route) => {
    const response = await route.fetch();
    const body = await response.json() as { sessions?: Record<string, unknown>[] };
    for (const row of body.sessions ?? []) row.managed = true;
    await route.fulfill({ response, json: body });
  });
  await openApp();
  await page.locator('.chat-row').first().click();
  const box = page.locator('section[data-pane="chat"]').getByRole('textbox', { name: 'Message' });
  await box.fill('/btw ');
  await box.press('Enter');
  const problem = page.locator('.chat-composer').getByRole('alert').filter({ hasText: 'Type /btw followed by your question' });
  await expect(problem).toBeVisible();
  const toolbar = page.getByRole('region', { name: 'Session Git toolbar' });
  await toolbar.locator('summary[aria-label="Export chat"]').click();
  await toolbar.getByRole('group', { name: 'Export chat options' }).getByRole('button', { name: /Copy as Markdown/ }).click();
  await expect(page.locator('.chat-composer').getByRole('status').filter({ hasText: 'Copied the whole chat' })).toBeVisible();
  await expect(problem).toHaveCount(0);
  // The note fades; the problem was never dismissed, so it is back.
  await expect(problem).toBeVisible({ timeout: 10_000 });
});
