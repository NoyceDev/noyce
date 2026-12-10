import path from 'node:path';
import { test, expect } from './fixtures';

test.beforeEach(async ({ page }) => {
  await page.route('**/app/app.js', (route) => route.fulfill({ path: path.resolve(__dirname, '../../crates/daemon/src/app-ui.js'), contentType: 'text/javascript' }));
  await page.route('**/app/app.css', (route) => route.fulfill({ path: path.resolve(__dirname, '../app-ui/app.css'), contentType: 'text/css' }));
});

test('hibernation setting persists via styled switch and segmented timeout control', async ({ page, openApp }) => {
  await openApp('#/');
  await page.getByRole('navigation', { name: 'Projects and chats' }).getByRole('button', { name: 'Settings' }).click();
  const dialog = page.getByRole('dialog');
  await dialog.locator('details.set-advanced > summary').click();
  await expect(dialog.getByText('Session hibernation', { exact: true })).toBeVisible();

  const toggle = dialog.getByRole('switch', { name: 'Auto-hibernate idle sessions' });
  await expect(toggle).toBeVisible();
  await expect(toggle).toHaveAttribute('aria-checked', 'true');

  const sixtyMin = dialog.getByRole('radiogroup', { name: 'Hibernate after' }).getByRole('radio', { name: '60 min' });
  await sixtyMin.click();
  await expect(sixtyMin).toHaveAttribute('aria-checked', 'true');

  await toggle.click();
  await expect(toggle).toHaveAttribute('aria-checked', 'false');
});

test('manual hibernate and wake show styled Hibernated badge in sidebar and workspace', async ({ page, openApp }) => {
  // Fixture chats are observed (read-only) sessions, so present them as managed sessions and
  // answer the hibernate and wake calls the way the daemon does.
  let hibernated = false;
  await page.route(/\/api\/v1\/sessions\?page=1/, async (route) => {
    const response = await route.fetch();
    const body = await response.json();
    const sessions = (body.sessions ?? []) as Record<string, unknown>[];
    for (const session of sessions) Object.assign(session, { managed: true, hibernated, freed_memory_bytes: hibernated ? 188 * 1024 * 1024 : null });
    await route.fulfill({ response, json: body });
  });
  await page.route(/\/api\/v1\/sessions\/[^/]+\/hibernate$/, (route) => {
    hibernated = true;
    return route.fulfill({ json: { ok: true, hibernated: true } });
  });
  await page.route(/\/api\/v1\/sessions\/[^/]+\/wake$/, (route) => {
    hibernated = false;
    return route.fulfill({ json: { ok: true, notice: null } });
  });
  await openApp('#/');

  const sidebar = page.getByRole('navigation', { name: 'Projects and chats' });
  await sidebar.locator('.chat-row-wrap summary').first().click();
  await page.getByRole('button', { name: 'Hibernate', exact: true }).click();

  await expect(sidebar.locator('.hibernated-badge').first()).toHaveText('Hibernated');

  await sidebar.locator('.chat-row').first().click();
  const banner = page.locator('.hibernated-banner');
  await expect(banner).toBeVisible();
  await expect(banner.locator('.hibernated-badge')).toHaveText('Hibernated');
  await expect(banner).toContainText('188 MB freed');

  await banner.getByRole('button', { name: 'Wake session' }).click();
  await expect(banner).toBeHidden();
  await expect(sidebar.locator('.hibernated-badge')).toHaveCount(0);
});

test('hibernation setting works on 390px phone viewport', async ({ page, openApp }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await openApp('#/');
  await page.getByRole('button', { name: 'Settings' }).click();
  const dialog = page.getByRole('dialog');
  await dialog.getByRole('button', { name: 'General' }).click();
  await dialog.locator('details.set-advanced > summary').click();
  await expect(dialog.getByText('Session hibernation', { exact: true })).toBeVisible();
  await expect(dialog.getByRole('radiogroup', { name: 'Hibernate after' })).toBeVisible();
});

test('a failed wake shows the daemon explanation with how to recover', async ({ page, openApp }) => {
  await page.route(/\/api\/v1\/sessions\?page=1/, async (route) => {
    const response = await route.fetch();
    const body = await response.json();
    for (const session of (body.sessions ?? []) as Record<string, unknown>[]) Object.assign(session, { managed: true, hibernated: true });
    await route.fulfill({ response, json: body });
  });
  await page.route(/\/api\/v1\/sessions\/[^/]+\/wake$/, (route) => route.fulfill({
    status: 422,
    json: { ok: false, message: 'Could not wake this claude-code session because launching `claude` failed. Verify the CLI is installed and on your PATH, then press Wake again.' },
  }));
  await openApp('#/');
  await page.getByRole('navigation', { name: 'Projects and chats' }).locator('.chat-row').first().click();
  await page.locator('.hibernated-banner').getByRole('button', { name: 'Wake session' }).click();
  await expect(page.getByRole('alert').filter({ hasText: 'Verify the CLI is installed' })).toBeVisible();
});
