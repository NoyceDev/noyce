import AxeBuilder from '@axe-core/playwright';
import { chmod, mkdtemp, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import path from 'node:path';
import type { Page } from '@playwright/test';
import { startDaemon } from './daemon';
import { expect, test } from './fixtures';

// Settings > Agents > "Use a long-lived Claude token for every Claude run in Noyce". The token is sent
// once and never comes back: the desktop answers with configured, a four-character hint and
// the last test. Set NOYCE_SHOTS_DIR to save screenshots of the section.

/** Token-shaped values built from parts, so none sits in the source. */
const GOOD = ['fake', 'oat', 'token', 'for', 'tests', 'wxyz'].join('_');
const BAD = ['fake', 'oat', 'token', 'that', 'fails', 'zbad'].join('_');
const REJECTED = 'This token was rejected. Run claude setup-token again and paste the new token.';

test.beforeEach(async ({ page }) => {
  await page.route('**/app/app.js', (route) => route.fulfill({ path: path.resolve(__dirname, '../../crates/daemon/src/app-ui.js'), contentType: 'text/javascript' }));
  await page.route('**/app/app.css', (route) => route.fulfill({ path: path.resolve(__dirname, '../app-ui/app.css'), contentType: 'text/css' }));
});

const section = (page: Page) => page.locator('section.set-group', { has: page.getByRole('heading', { name: 'Long-lived Claude token', exact: true }) });

async function openAgents(page: Page) {
  await page.getByRole('button', { name: /Settings/i }).first().click();
  await page.getByRole('button', { name: 'Agents', exact: true }).click();
  await expect(section(page)).toBeVisible();
}

async function shot(page: Page, name: string) {
  const dir = process.env.NOYCE_SHOTS_DIR;
  if (!dir) return;
  await section(page).scrollIntoViewIfNeeded();
  await section(page).screenshot({ path: path.join(dir, `claude-token-${name}.png`) });
}

test('searching for a lapsed login finds the long-lived token for bots and schedules', async ({ page, openApp }) => {
  await page.route('**/api/v1/settings/claude-token', (route) => route.fulfill({ json: { configured: false, hint: null, enabled: false, in_use: false, last_test: null, failing: null, macos: false } }));
  await openApp();
  await page.getByRole('button', { name: /Settings/i }).first().click();
  for (const words of ['login expired', 'bots schedules', 'setup-token']) {
    await page.getByRole('searchbox', { name: 'Search settings' }).fill(words);
    await expect(page.getByRole('button', { name: 'Agents', exact: true })).toBeVisible();
  }
  await page.getByRole('button', { name: 'Agents', exact: true }).click();
  await expect(section(page).getByTestId('claude-token-unattended')).toContainText('bots, scheduled tasks and automations');
  await expect(section(page).getByTestId('claude-token-unattended')).toContainText('cannot show exact limits');
});

test('each WSL distro with Claude gets its own token section that saves to its own slot', async ({ page, openApp }) => {
  const empty = { configured: false, hint: null, enabled: false, in_use: false, last_test: null, failing: null, macos: false };
  const posted: { url: string; body: unknown }[] = [];
  await page.route('**/api/v1/settings/claude-token', (route) => route.fulfill({ json: empty }));
  await page.route('**/api/v1/settings/claude-token/wsl', (route) => route.fulfill({ json: { distros: [{ ...empty, distro: 'Ubuntu-22.04' }] } }));
  await page.route('**/api/v1/settings/claude-token/wsl/Ubuntu-22.04', async (route) => {
    if (route.request().method() === 'POST') {
      const body = route.request().postDataJSON() as { token?: string };
      posted.push({ url: route.request().url(), body });
      return route.fulfill({ json: { ...empty, configured: true, enabled: true, in_use: true, hint: body.token?.slice(-4) ?? null } });
    }
    await route.fulfill({ json: empty });
  });
  await openApp();
  await openAgents(page);
  const wsl = page.locator('section.set-group', { has: page.getByRole('heading', { name: 'Long-lived Claude token: WSL (Ubuntu-22.04)', exact: true }) });
  await expect(wsl).toBeVisible();
  await expect(wsl).toContainText('This computer');
  await expect(wsl.getByText('wsl -d Ubuntu-22.04 claude setup-token')).toBeVisible();
  await wsl.getByLabel('Long-lived Claude token in WSL (Ubuntu-22.04)').fill(GOOD);
  await wsl.getByRole('button', { name: 'Save' }).click();
  await expect(wsl.getByText('Saved, ends in …wxyz').first()).toBeVisible();
  expect(posted).toHaveLength(1);
  expect(posted[0].url).toMatch(/claude-token\/wsl\/Ubuntu-22\.04$/);
  // This computer's section is untouched and still has no token.
  await expect(section(page).getByText('Not set up')).toBeVisible();
});

test('saves a token without ever showing it, tests it, shows a failure and removes it', async ({ page, openApp }) => {
  type State = { configured: boolean; hint: string | null; enabled: boolean; in_use: boolean; last_test: unknown; failing: unknown; macos: boolean; result?: unknown };
  const empty: State = { configured: false, hint: null, enabled: false, in_use: false, last_test: null, failing: null, macos: false };
  let state: State = { ...empty };
  const posted: unknown[] = [];
  await page.route('**/api/v1/settings/claude-token', async (route) => {
    const method = route.request().method();
    if (method === 'POST') {
      const body = route.request().postDataJSON() as { token?: string; enabled?: boolean };
      posted.push(body);
      if (body.token) state = { ...state, configured: true, hint: body.token.slice(-4), enabled: true, in_use: true, failing: null, last_test: null };
      if (typeof body.enabled === 'boolean') state = { ...state, enabled: body.enabled, in_use: body.enabled };
    } else if (method === 'DELETE') {
      state = { ...empty };
    }
    await route.fulfill({ json: state });
  });
  await page.route('**/api/v1/settings/claude-token/test', async (route) => {
    const result = { ok: false, outcome: 'rejected', message: REJECTED, at: '2026-12-05T10:00:00Z' };
    state = { ...state, last_test: result, in_use: false, failing: { reason: 'Claude refused the token when a run started (401, invalid bearer token). Noyce is using your normal Claude sign-in until you save a new token or a test passes.', at: '2026-12-05T09:58:00Z' } };
    await route.fulfill({ json: { ...state, result } });
  });

  await openApp('#/');
  await openAgents(page);
  const group = section(page);
  await expect(group.getByText('Use a long-lived Claude token for every Claude run in Noyce')).toBeVisible();
  await expect(group.getByText('Not set up')).toBeVisible();
  await expect(group.getByRole('switch', { name: 'Use a long-lived Claude token for every Claude run in Noyce' })).toBeDisabled();
  const axe = await new AxeBuilder({ page }).include('[data-testid="claude-token-section"]').withTags(['wcag2a', 'wcag2aa', 'wcag22aa']).analyze();
  expect(axe.violations).toEqual([]);
  await shot(page, 'normal');

  // A pasted value that cannot be a token is caught before anything is sent.
  const field = group.getByLabel('Long-lived Claude token', { exact: true });
  await expect(field).toHaveAttribute('type', 'password');
  await field.fill('short');
  await group.getByRole('button', { name: 'Save', exact: true }).click();
  await expect(group.getByRole('alert')).toContainText('too short');
  expect(posted).toEqual([]);

  await field.fill(GOOD);
  await group.getByRole('button', { name: 'Save', exact: true }).click();
  await expect(group.getByText(/Saved, ends in …wxyz/).first()).toBeVisible();
  await expect(group.getByText('In use')).toBeVisible();
  await expect(field).toHaveValue('');
  expect(posted).toEqual([{ token: GOOD }]);
  // The token itself is nowhere on the page once saved.
  expect(await page.content()).not.toContain(GOOD);
  await shot(page, 'saved');

  await group.getByRole('button', { name: 'Test', exact: true }).click();
  await expect(group.getByTestId('claude-token-test')).toContainText(REJECTED);
  await expect(group.getByTestId('claude-token-failing')).toContainText('Not working since');
  await expect(group.getByText('Not working', { exact: true })).toBeVisible();
  const failedAxe = await new AxeBuilder({ page }).include('[data-testid="claude-token-section"]').withTags(['wcag2a', 'wcag2aa', 'wcag22aa']).analyze();
  expect(failedAxe.violations).toEqual([]);
  await shot(page, 'test-failed');

  await group.getByRole('switch', { name: 'Use a long-lived Claude token for every Claude run in Noyce' }).click();
  await expect(group.getByText(/Turned off/)).toBeVisible();
  expect(posted.at(-1)).toEqual({ enabled: false });

  await group.getByRole('button', { name: 'Remove', exact: true }).click();
  await page.getByRole('alertdialog', { name: 'Remove the Claude token?' }).getByRole('button', { name: 'Remove', exact: true }).click();
  await expect(group.getByText('Not set up')).toBeVisible();
  await expect(group.getByText(/Token removed/)).toBeVisible();
});

test('a save the desktop refuses says what happened and how to recover', async ({ page, openApp }) => {
  await page.route('**/api/v1/settings/claude-token', async (route) => {
    if (route.request().method() === 'GET') {
      await route.fulfill({ json: { configured: false, hint: null, enabled: false, in_use: false, last_test: null, failing: null, macos: true } });
      return;
    }
    await route.fulfill({ status: 500, json: { ok: false, message: "Noyce could not save the Claude token in your system's secure storage (Credential Manager, Keychain or Secret Service). Make sure it is available and unlocked, then try again." } });
  });
  await openApp('#/');
  await openAgents(page);
  const group = section(page);
  await expect(group.getByTestId('claude-token-macos')).toContainText('On macOS this starts off');
  await group.getByLabel('Long-lived Claude token', { exact: true }).fill(GOOD);
  await group.getByRole('button', { name: 'Save', exact: true }).click();
  await expect(group.getByRole('alert')).toContainText('then try again');
});

test.describe('with a stand-in claude on PATH', () => {
  test.skip(process.platform === 'win32', 'the stand-in CLI is a shell script');

  test('the Test button runs Claude with only the token, in a scratch home', async ({ page }) => {
    // A fresh scratch folder holds the stand-in; the real Claude install is never touched.
    const bin = await mkdtemp(path.join(tmpdir(), 'noyce-e2e-fake-claude-'));
    await writeFile(path.join(bin, 'claude'), [
      '#!/bin/sh',
      // Only the token, never the daemon's own home or Claude folder, and no API key.
      '[ "$HOME" != "$NOYCE_HOME" ] || exit 4',
      'case "$CLAUDE_CONFIG_DIR" in "$HOME"/*) ;; *) exit 5;; esac',
      '[ -z "$ANTHROPIC_API_KEY$ANTHROPIC_AUTH_TOKEN" ] || exit 6',
      'case "$CLAUDE_CODE_OAUTH_TOKEN" in',
      '  *zbad) echo \'{"type":"result","is_error":true,"result":"API Error: 401 {\\"type\\":\\"error\\",\\"error\\":{\\"type\\":\\"authentication_error\\",\\"message\\":\\"Invalid bearer token\\"}}"}\'; exit 1;;',
      '  "") exit 7;;',
      '  *) echo \'{"type":"result","is_error":false,"result":"OK"}\';;',
      'esac',
      '',
    ].join('\n'));
    await chmod(path.join(bin, 'claude'), 0o755);
    const daemon = await startDaemon({ binFirst: bin });
    try {
      await page.goto(daemon.consoleUrl);
      await expect(page.locator('.app')).toBeVisible();
      await openAgents(page);
      const group = section(page);
      const field = group.getByLabel('Long-lived Claude token', { exact: true });
      // A pasted, unsaved token is tested without being stored anywhere.
      await field.fill(GOOD);
      await group.getByRole('button', { name: 'Test', exact: true }).click();
      await expect(group.getByTestId('claude-token-test')).toContainText('Test passed', { timeout: 30_000 });
      await expect(group.getByTestId('claude-token-test')).toContainText('The token works.');
      await field.fill(BAD);
      await group.getByRole('button', { name: 'Test', exact: true }).click();
      await expect(group.getByTestId('claude-token-test')).toContainText(REJECTED, { timeout: 30_000 });
    } finally {
      await page.unrouteAll({ behavior: 'ignoreErrors' });
      await daemon.stop();
      await rm(bin, { recursive: true, force: true });
    }
  });
});
