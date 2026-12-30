import { expect, test } from './fixtures';

const fail = (route: import('@playwright/test').Route, error: string, delay = 400) =>
  new Promise<void>((resolve) => setTimeout(resolve, delay)).then(() => route.fulfill({ status: 500, contentType: 'application/json', body: JSON.stringify({ error }) }));

test('insights shows a shaped skeleton while loading, then the reason and a styled Retry that recovers', async ({ page, openApp }) => {
  let attempt = 0;
  await page.route('**/api/v1/command', (route) => {
    if (route.request().postDataJSON()?.type !== 'insights') return route.continue();
    attempt += 1;
    return attempt === 1 ? fail(route, 'database busy') : route.continue();
  });
  // The fixture chats are older than 30 days.
  await page.addInitScript(() => localStorage.setItem('noyce-app-range', 'all'));
  await openApp('#/insights');
  await expect(page.locator('.insights-page .sk-insights')).toBeVisible();
  const alert = page.locator('.insights-page .load-error[role="alert"]');
  await expect(alert).toBeVisible();
  await expect(alert).toContainText('Could not load insights');
  await expect(page.locator('.insights-page .sk-insights')).toHaveCount(0);
  const retry = alert.getByRole('button', { name: /Retry/ });
  await expect(retry).toHaveClass(/btn/);
  await retry.click();
  await expect(page.getByRole('region', { name: 'Usage summary' })).toBeVisible();
  await expect(alert).toHaveCount(0);
});

test('settings shows a shaped skeleton while loading, then the reason and a styled Retry that recovers', async ({ page, openApp }) => {
  let broken = true;
  await page.route(/\/api\/v1\/routing\/policy/, (route) => (broken ? fail(route, 'config unreadable') : route.continue()));
  await openApp();
  await page.getByRole('navigation', { name: 'Projects and chats' }).getByRole('button', { name: 'Settings' }).click();
  const dialog = page.getByRole('dialog');
  await expect(dialog.locator('.sk').first()).toBeVisible();
  const alert = dialog.locator('.load-error[role="alert"]');
  await expect(alert).toBeVisible();
  await expect(alert).toContainText('Could not load general settings');
  await expect(alert).toContainText('config unreadable');
  broken = false;
  await alert.getByRole('button', { name: /Retry/ }).click();
  await expect(alert).toHaveCount(0);
});

test('sidebar shows row skeletons while chats load and respects reduced motion', async ({ page, openApp }) => {
  await page.emulateMedia({ reducedMotion: 'reduce' });
  let release: () => void = () => undefined;
  const gate = new Promise<void>((resolve) => { release = resolve; });
  let held = false;
  await page.route(/\/api\/v1\/sessions\?page=1/, async (route) => {
    if (!held) { held = true; await gate; }
    return route.continue();
  });
  await openApp();
  const sk = page.locator('.sidebar .sk-rows .sk').first();
  await expect(sk).toBeVisible();
  expect(await sk.evaluate((el) => getComputedStyle(el).animationName)).toBe('none');
  release();
  await expect(page.locator('.sidebar .chat-row').first()).toBeVisible();
  await expect(page.locator('.sidebar .sk-rows')).toHaveCount(0);
});

test('spending limits in Insights show the reason and a Retry when they fail to load', async ({ page, openApp }) => {
  let attempt = 0;
  await page.route('**/api/v1/rules', (route) => {
    attempt += 1;
    return attempt === 1 ? fail(route, 'rules unavailable') : route.fulfill({ json: [] });
  });
  await openApp('#/insights');
  const alert = page.locator('.spend-limits [role="alert"]');
  await expect(alert).toContainText('Could not load your spending limits');
  await alert.getByRole('button', { name: 'Retry' }).click();
  await expect(alert).toHaveCount(0);
  await expect(page.getByLabel('Warning amount in dollars')).toBeEnabled();
});

test('chat shows a chat skeleton while messages load, then the reason and a styled Retry that recovers', async ({ page, openApp }) => {
  let attempt = 0;
  await page.route(/\/api\/v1\/sessions\/[^/]+\/chat\?/, (route) => {
    attempt += 1;
    return attempt === 1 ? fail(route, 'history locked') : route.continue();
  });
  await openApp();
  await page.locator('.sidebar .chat-row').first().click();
  await expect(page.locator('.sk-chat')).toBeVisible();
  const alert = page.locator('.notice[role="alert"]').filter({ hasText: 'Could not load this chat' });
  await expect(alert).toBeVisible();
  await expect(alert).toContainText('history locked');
  await alert.getByRole('button', { name: 'Retry' }).click();
  await expect(alert).toHaveCount(0);
});
