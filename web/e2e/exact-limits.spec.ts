import AxeBuilder from '@axe-core/playwright';
import path from 'node:path';
import type { Page } from '@playwright/test';
import { expect, test } from './fixtures';

// Settings > Agents > Exact limits: one identical switch per provider the desktop lists.
// The list itself comes from the real daemon; turning one on is answered here so the test
// never reads a real sign-in or contacts a provider.

test.beforeEach(async ({ page }) => {
  await page.route('**/app/app.js', (route) => route.fulfill({ path: path.resolve(__dirname, '../../crates/daemon/src/app-ui.js'), contentType: 'text/javascript' }));
  await page.route('**/app/app.css', (route) => route.fulfill({ path: path.resolve(__dirname, '../app-ui/app.css'), contentType: 'text/css' }));
});

const section = (page: Page) => page.locator('section.set-group', { has: page.getByRole('heading', { name: 'Exact limits', exact: true }) });

const SIGNED_OUT = 'Codex is signed out, so limits cannot refresh. Run `codex login` in a terminal; limits update within five minutes. Codex has no second sign-in that can read limits.';

test('every provider has the same switch, and a signed-out one says how to recover', async ({ page, openApp }) => {
  const posted: { id: string; body: unknown }[] = [];
  await page.route('**/api/v1/limits/*', async (route) => {
    const id = route.request().url().split('/').pop() ?? '';
    const body = route.request().postDataJSON() as { enabled: boolean };
    posted.push({ id, body });
    const listed = await (await route.fetch({ url: route.request().url().replace(/\/[^/]+$/, ''), method: 'GET' })).json() as { providers: { id: string }[] };
    const providers = listed.providers.map((p) => (p.id === id ? { ...p, enabled: body.enabled, issue: body.enabled ? SIGNED_OUT : null } : p));
    await route.fulfill({ json: { ok: true, provider: id, enabled: body.enabled, providers } });
  });
  await openApp('#/');
  await page.getByRole('button', { name: /Settings/i }).first().click();
  await page.getByRole('button', { name: 'Agents', exact: true }).click();
  // The Agents page shows a loading state first, and the Terminal agents form (with its own Advanced area) can render before the provider list does.
  await expect(page.getByRole('button', { name: 'Run setup again' })).toBeVisible();
  await page.locator('details.set-advanced > summary').first().click();
  const group = section(page);
  await expect(group).toBeVisible();
  for (const name of ['Claude', 'Codex', 'Antigravity']) {
    const sw = group.getByRole('switch', { name: `Exact ${name} limits` });
    await expect(sw).toBeVisible();
    await expect(sw).toHaveAttribute('aria-checked', 'false');
    // Before it is turned on, each row says whose app uses the sign-in and what that can risk.
    await expect(group.getByTestId(`limits-terms-${name.toLowerCase()}`)).toHaveText(
      `Your ${name} sign-in is used by Noyce, not by ${name}'s own app. The provider may not allow that, and it could affect your account. Without this, Noyce estimates your limits.`,
    );
  }
  await expect(group.getByText('Off', { exact: true })).toHaveCount(3);

  await group.getByRole('switch', { name: 'Exact Codex limits' }).click();
  expect(posted).toEqual([{ id: 'codex', body: { enabled: true } }]);
  await expect(group.getByRole('switch', { name: 'Exact Codex limits' })).toHaveAttribute('aria-checked', 'true');
  await expect(group.getByTestId('limits-issue-codex')).toHaveText(SIGNED_OUT);
  await expect(group.getByText('Needs attention')).toBeVisible();
  const axe = await new AxeBuilder({ page }).include('[data-testid="limits-section"]').withTags(['wcag2a', 'wcag2aa', 'wcag22aa']).analyze();
  expect(axe.violations).toEqual([]);

  await group.getByRole('switch', { name: 'Exact Codex limits' }).click();
  expect(posted.at(-1)).toEqual({ id: 'codex', body: { enabled: false } });
  await expect(group.getByTestId('limits-issue-codex')).toHaveCount(0);
});
