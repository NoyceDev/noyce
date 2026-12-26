import { expect, test } from './fixtures';

// The Android app asks the page first when someone swipes back. `noyceBack` closes what is on top
// and says so; when nothing is left to close the app goes to the background, still running.
test.use({ hasTouch: true, isMobile: true, viewport: { width: 375, height: 812 } });

const back = (page: import('@playwright/test').Page) => page.evaluate(() => (window as unknown as { noyceBack(): boolean }).noyceBack());

test('back closes what is open, then goes from a chat to Home, then leaves the app', async ({ page, openApp }) => {
  await openApp();
  const tabs = page.getByRole('navigation', { name: 'Main' });
  await expect(tabs).toBeVisible();
  expect(await back(page)).toBe(false);

  const chats = page.getByRole('navigation', { name: 'Projects and chats' });
  await chats.locator('.chat-row, [data-session-id], a[href^="#/chat/"]').first().click();
  const reply = page.getByRole('button', { name: 'Copy reply' }).first();
  await expect(reply).toBeVisible();

  // The activity over the chat, then the overview, then the chat itself.
  await page.getByRole('button', { name: 'Show activity' }).click();
  const activity = page.getByRole('dialog', { name: 'Activity feed' });
  await expect(activity).toBeVisible();
  expect(await back(page)).toBe(true);
  await expect(activity).toHaveCount(0);
  await page.getByRole('button', { name: 'Show overview' }).click();
  await expect(page.getByRole('button', { name: 'Back to chat', exact: true })).toBeVisible();
  expect(await back(page)).toBe(true);
  await expect(page.getByRole('button', { name: 'Back to Home' })).toBeVisible();
  await expect(chats).toBeHidden();
  expect(await back(page)).toBe(true);
  await expect(chats).toBeVisible();
  expect(await back(page)).toBe(false);
});

test('back leaves a settings page for the list, the list for the app, and any other tab for Home, New chat too', async ({ page, openApp }) => {
  await openApp();
  const tabs = page.getByRole('navigation', { name: 'Main' });
  await tabs.getByRole('button', { name: 'Tasks' }).click();
  await expect(tabs.getByRole('button', { name: 'Tasks' })).toHaveAttribute('aria-current', 'page');
  await tabs.getByRole('button', { name: 'Settings' }).click();
  const settings = page.getByRole('dialog');
  await settings.getByRole('button', { name: 'Appearance' }).click();
  await expect(settings.getByRole('heading', { name: 'Appearance', level: 1 })).toBeVisible();
  expect(await back(page)).toBe(true);
  await expect(settings.getByRole('heading', { name: 'Appearance', level: 1 })).toHaveCount(0);
  await expect(settings).toBeVisible();
  expect(await back(page)).toBe(true);
  await expect(settings).toHaveCount(0);
  expect(await back(page)).toBe(true);
  const home = page.getByRole('navigation', { name: 'Projects and chats' });
  await expect(home).toBeVisible();
  await home.getByRole('button', { name: 'New chat', exact: true }).click();
  await expect(home).toBeHidden();
  expect(await back(page)).toBe(true);
  await expect(home).toBeVisible();
  expect(await back(page)).toBe(false);
});
