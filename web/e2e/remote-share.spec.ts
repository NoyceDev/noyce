import type { Page } from '@playwright/test';
import { expect, test } from './fixtures';

const SWITCH = 'Show this chat on your phone';

/** Opens the first listed chat and returns its row and Overview. */
async function openFirstChat(page: Page) {
  const row = page.getByRole('navigation', { name: 'Projects and chats' }).locator('.chat-row-wrap').first();
  await expect(row).toBeVisible();
  const title = (await row.locator('.chat-row .title').textContent())?.trim() || '';
  await row.locator('.chat-row').click();
  const overview = page.getByRole('complementary', { name: 'Overview' });
  await expect(overview).toBeVisible();
  return { row, title, overview };
}

// Against the real daemon, which is signed out in tests: the switch in Overview shares the chat, the
// sidebar badge follows, both survive a reload, and the reason a phone cannot open it yet is said.
test('the Overview shares a chat with Remote, says what is in the way, and stops sharing', async ({ page, openApp }) => {
  await openApp();
  const { row, title, overview } = await openFirstChat(page);
  const remote = overview.getByRole('switch', { name: SWITCH });
  await expect(remote).toHaveAttribute('aria-checked', 'false');
  await expect(row.locator('.remote-chat-badge')).toHaveCount(0);
  await expect(overview.locator('.ov-note')).toHaveCount(0);

  await remote.click();
  await expect(remote).toHaveAttribute('aria-checked', 'true');
  await expect(row.locator('.remote-chat-badge')).toHaveAttribute('title', 'Shared with Remote');
  await expect(overview.locator('.ov-note')).toContainText('This computer is signed out');

  await page.reload();
  await expect(remote).toHaveAttribute('aria-checked', 'true');
  await expect(row.locator('.remote-chat-badge')).toBeVisible();
  await overview.getByRole('button', { name: 'Sign in' }).click();
  await expect(page.getByRole('heading', { name: 'Account' }).first()).toBeVisible();
  await page.keyboard.press('Escape');

  await remote.click();
  await expect(remote).toHaveAttribute('aria-checked', 'false');
  await expect(row.locator('.remote-chat-badge')).toHaveCount(0);
  await expect(overview.locator('.ov-note')).toHaveCount(0);

  // The three-dot menu no longer has it.
  await row.hover();
  await row.getByLabel(`Actions for ${title}`, { exact: true }).click();
  await expect(row.getByRole('button', { name: 'Archive', exact: true })).toBeVisible();
  await expect(row.getByRole('button', { name: /Remote/ })).toHaveCount(0);
});

test('with Remote off on this computer, a shared chat says so and turns it on', async ({ page, openApp }) => {
  let enabled = false;
  let refuse = true;
  await page.route('**/api/v1/auth/session', (route) => route.fulfill({ json: { paired: true, email: null } }));
  await page.route('**/api/v1/remote/toggle', (route) => {
    if (route.request().method() === 'POST') {
      if (refuse) { refuse = false; return route.fulfill({ status: 502, json: { error: 'Phone access was not turned on.' } }); }
      enabled = true;
    }
    return route.fulfill({ json: { enabled, auto_on_lock: false, screen_locked: false, effective_enabled: enabled, headless: false, host_name: 'LAPTOP' } });
  });
  await openApp();
  const { overview } = await openFirstChat(page);
  await overview.getByRole('switch', { name: SWITCH }).click();
  await expect(overview.locator('.ov-note')).toContainText('Remote is off on this computer');
  // A refused change keeps the note and says why.
  await overview.getByRole('button', { name: 'Turn on Remote' }).click();
  await expect(overview.getByRole('alert')).toContainText('Phone access was not turned on');
  await expect(overview.getByRole('button', { name: 'Turn on Remote' })).toBeVisible();
  await overview.getByRole('button', { name: 'Turn on Remote' }).click();
  await expect(overview.locator('.ov-note')).toHaveCount(0);
  await expect(overview.getByRole('switch', { name: SWITCH })).toHaveAttribute('aria-checked', 'true');
  // Left as it was found: the daemon is shared by the tests of a worker.
  await overview.getByRole('switch', { name: SWITCH }).click();
  await expect(overview.getByRole('switch', { name: SWITCH })).toHaveAttribute('aria-checked', 'false');
});
