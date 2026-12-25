import path from 'node:path';
import type { Page } from '@playwright/test';
import { test, expect } from './fixtures';

test.beforeEach(async ({ page }) => {
  await page.route('**/app/app.js', (route) =>
    route.fulfill({ path: path.resolve(__dirname, '../../crates/daemon/src/app-ui.js'), contentType: 'text/javascript' }),
  );
  await page.route('**/app/app.css', (route) =>
    route.fulfill({ path: path.resolve(__dirname, '../app-ui/app.css'), contentType: 'text/css' }),
  );
  // The browser half of the sign-in is not part of this test: record where it would go.
  await page.addInitScript(() => {
    (window as unknown as { __opened: string[] }).__opened = [];
    window.open = ((url: string) => { (window as unknown as { __opened: string[] }).__opened.push(String(url)); return null; }) as typeof window.open;
  });
});

type Item = { provider: string; name: string; connection: Record<string, unknown> | null; sign_in_available: boolean | null };

function items(overrides: Partial<Record<string, Partial<Item>>> = {}): Item[] {
  return (['github', 'gitlab', 'linear', 'jira', 'bitbucket'] as const).map((provider) => ({
    provider,
    name: provider,
    connection: null,
    sign_in_available: true,
    ...overrides[provider],
  }));
}

const jiraConnection = {
  provider: 'jira',
  method: 'oauth',
  account: { id: 'acc-1', login: 'ada@example.com', name: 'Ada' },
  site: { url: 'https://acme.atlassian.net', cloud_id: 'cloud-1', name: 'acme' },
  connected_at: '2026-12-16T10:00:00Z',
  status: 'ok',
};

async function openSection(page: Page, openApp: (hash: string) => Promise<void>, name: string) {
  await openApp('#/');
  await page.getByRole('button', { name: /Settings/i }).first().click();
  await page.getByRole('button', { name, exact: true }).click();
  await expect(page.getByRole('heading', { name, exact: true })).toBeVisible();
}

test('Jira sign-in opens the browser, waits for it, then shows who is connected', async ({ page, openApp }) => {
  let list = items();
  let polls = 0;
  const started: string[] = [];
  await page.route('**/api/v1/connections', (route) =>
    route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify({ items: list }) }),
  );
  await page.route('**/api/v1/connections/jira/start', async (route) => {
    started.push(route.request().method());
    await route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify({ flow_id: 'flow-1', url: 'https://noyce.dev/api/oauth/jira/begin?state=x' }) });
  });
  await page.route('**/api/v1/connections/flow/flow-1', async (route) => {
    polls += 1;
    if (polls < 2) {
      await route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify({ status: 'pending' }) });
      return;
    }
    list = items({ jira: { connection: jiraConnection } });
    await route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify({ status: 'done', account: 'ada@example.com' }) });
  });
  await page.route('**/api/v1/connections/jira', async (route) => {
    if (route.request().method() !== 'DELETE') return route.fallback();
    list = items();
    await route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify({ ok: true, note: 'Jira keeps its own record of apps you allowed. To remove Noyce there too, open your Atlassian account settings, Connected apps.' }) });
  });

  await openSection(page, openApp, 'Jira');
  // Signing in is the main path; the API token form waits behind its toggle.
  await expect(page.getByText('Use an API token instead')).toBeVisible();
  await page.getByRole('button', { name: 'Sign in with Jira' }).click();
  await expect(page.getByRole('status').filter({ hasText: 'Finish signing in to Jira in your browser' })).toBeVisible();
  expect(started).toEqual(['POST']);
  expect(await page.evaluate(() => (window as unknown as { __opened: string[] }).__opened)).toEqual(['https://noyce.dev/api/oauth/jira/begin?state=x']);

  await expect(page.getByRole('status').filter({ hasText: 'Signed in to Jira as ada@example.com.' })).toBeVisible({ timeout: 10_000 });
  await expect(page.getByText('Connected as Ada (ada@example.com) on acme.atlassian.net. Noyce renews the sign-in on its own.')).toBeVisible();

  await page.getByRole('button', { name: 'Sign out' }).click();
  await expect(page.getByRole('status').filter({ hasText: 'Connected apps' })).toBeVisible();
  await expect(page.getByRole('button', { name: 'Sign in with Jira' })).toBeVisible();
});

test('a failed sign-in says why, and an expired one asks to sign in again', async ({ page, openApp }) => {
  const list = items({ gitlab: { connection: { ...jiraConnection, provider: 'gitlab', site: undefined, account: { id: '7', login: 'octo' }, status: 'needs_sign_in', last_error: 'GitLab no longer accepts the saved sign-in. Sign in again.' } } });
  await page.route('**/api/v1/connections', (route) =>
    route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify({ items: list }) }),
  );
  await page.route('**/api/v1/connections/gitlab/start', (route) =>
    route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify({ flow_id: 'flow-2', url: 'https://noyce.dev/api/oauth/gitlab/begin' }) }),
  );
  await page.route('**/api/v1/connections/flow/flow-2', (route) =>
    route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify({ status: 'failed', message: 'You cancelled the GitLab sign-in. Nothing was saved.' }) }),
  );

  await openSection(page, openApp, 'GitLab');
  await expect(page.getByText('GitLab needs you to sign in again')).toBeVisible();
  await expect(page.getByText('GitLab no longer accepts the saved sign-in. Sign in again.')).toBeVisible();
  await page.getByRole('button', { name: 'Sign in again' }).click();
  await expect(page.getByRole('alert').filter({ hasText: 'You cancelled the GitLab sign-in. Nothing was saved.' })).toBeVisible({ timeout: 10_000 });
});

test('when signing in is not available, the token form is open and the button explains', async ({ page, openApp }) => {
  await page.route('**/api/v1/connections', (route) =>
    route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify({ items: items({ bitbucket: { sign_in_available: false } }) }) }),
  );
  await openSection(page, openApp, 'Bitbucket');
  await expect(page.getByRole('button', { name: 'Sign in with Bitbucket' })).toBeDisabled();
  await expect(page.getByText('Signing in to Bitbucket is not available yet. Use a token below instead.')).toBeVisible();
  await expect(page.getByLabel('Bitbucket workspace')).toBeVisible();
});

test('a sign-in the computers share says that signing out is for all of them', async ({ page, openApp }) => {
  let list = items({ jira: { connection: { ...jiraConnection, shared: true } } });
  await page.route('**/api/v1/connections', (route) =>
    route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify({ items: list }) }),
  );
  await page.route('**/api/v1/connections/jira', async (route) => {
    if (route.request().method() !== 'DELETE') return route.fallback();
    list = items();
    await route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify({ ok: true, note: 'Signed out of Jira on all your computers. One that is off signs out when it is back.' }) });
  });
  await openSection(page, openApp, 'Jira');
  await expect(page.getByText('Your computers share it, so signing out here signs all of them out.')).toBeVisible();
  await page.getByRole('button', { name: 'Sign out' }).click();
  await expect(page.getByRole('status').filter({ hasText: 'Signed out of Jira on all your computers.' })).toBeVisible();
});
