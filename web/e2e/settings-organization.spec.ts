import { test, expect } from './fixtures';
import { mkdir } from 'node:fs/promises';
import path from 'node:path';
// Tests here use the new chat's message box, which shows only with an agent installed (fixtures.ts).
test.use({ claudeInstalled: true });

/** The token form sits under a closed "instead" area once sign-in is offered: open it. */
async function openTokenForm(page: import('@playwright/test').Page) {
  const closed = page.locator('details.set-advanced:not([open]) > summary');
  for (const summary of await closed.all()) await summary.click();
}

// Settings pages sit in groups; every page must stay reachable, and the search finds a page by a
// setting on it, not only by its name.
const GROUPS: [string, string[]][] = [
  ['General', ['General', 'Jake', 'Profiles', 'Appearance', 'Keyboard', 'Notifications']],
  ['Agents', ['Agents', 'Machines', 'Agent habits', 'Quick actions', 'MCP servers', 'Computer use', 'Plugins']],
  ['Integrations', ['GitHub', 'GitLab', 'Bitbucket', 'Jira', 'Linear', 'Slack', 'Discord', 'Spotify']],
  ['Phone and account', ['Devices and phone', 'Account']],
  ['Advanced', ['Advanced', 'Diagnostics']],
  ['Help', ['Report a problem', 'About']],
];

test('every settings page is reachable from its group on the desktop', async ({ page, openApp }, testInfo) => {
  await openApp('#settings');
  const dialog = page.getByRole('dialog');
  const nav = dialog.getByRole('navigation', { name: 'Settings sections' });
  for (const [group, sections] of GROUPS) {
    const box = nav.getByRole('group', { name: group, exact: true });
    await expect(box.getByRole('button')).toHaveText(sections.map((s) => new RegExp(`^${s}`)));
    for (const s of sections) {
      await box.getByRole('button', { name: s, exact: true }).click();
      await expect(dialog.getByRole('heading', { level: 1, name: s, exact: true })).toBeVisible();
      await expect(box.getByRole('button', { name: s, exact: true })).toHaveAttribute('aria-current', 'page');
    }
  }
  // Integrations say whether they are connected, read from the same settings their pages use.
  await expect(nav.getByRole('button', { name: 'GitLab', exact: true })).toHaveAccessibleDescription(/^(Connected|Not connected)$/);
  await expect(nav.getByRole('button', { name: 'Discord', exact: true })).toHaveAccessibleDescription(/^(Connected|Not connected)$/);
  await testInfo.attach('settings-desktop', { body: await page.screenshot(), contentType: 'image/png' });
});

test('settings search filters pages by name and by a setting on them', async ({ page, openApp }) => {
  await openApp('#settings');
  const dialog = page.getByRole('dialog');
  const nav = dialog.getByRole('navigation', { name: 'Settings sections' });
  const search = nav.getByRole('searchbox', { name: 'Search settings' });

  await search.fill('theme');
  await expect(nav.getByRole('button')).toHaveText([/^Appearance/]);
  await search.fill('token');
  await expect(nav.getByRole('button', { name: 'Agents', exact: true })).toBeVisible();
  await expect(nav.getByRole('button', { name: 'Jira', exact: true })).toBeVisible();
  await expect(nav.getByRole('button', { name: 'Appearance', exact: true })).toBeHidden();

  // A group name finds its pages; Enter opens the first.
  await search.fill('integrations');
  await expect(nav.getByRole('button')).toHaveCount(8);
  await search.press('Enter');
  await expect(dialog.getByRole('heading', { level: 1 })).toHaveText('GitHub');

  // Rows added by later features are found by what they set.
  for (const [query, page] of [['exact limits', 'Agents'], ['browser pane', 'Agents'], ['handoff summary', 'General'], ['discord', 'Discord'], ['spotify', 'Spotify'], ['client id', 'Spotify'], ['control devices', 'Agents'], ['android simulator', 'Agents']]) {
    await search.fill(query);
    await expect(nav.getByRole('button', { name: page, exact: true })).toBeVisible();
  }

  await search.fill('zzzz');
  await expect(nav.getByRole('status')).toHaveText('No settings match "zzzz". Try a shorter word, like token or theme.');
  await expect(nav.getByRole('button')).toHaveCount(0);

  // Escape clears the search first and keeps Settings open; the next Escape closes it.
  await search.press('Escape');
  await expect(search).toHaveValue('');
  await expect(dialog).toBeVisible();
  await expect(nav.getByRole('button', { name: 'About', exact: true })).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(dialog).toBeHidden();
});

test('on a phone the settings list keeps the groups, search and 44px rows', async ({ page, openApp }, testInfo) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await openApp('#settings');
  const nav = page.getByRole('navigation', { name: 'Settings sections' });
  await expect(nav.getByRole('group', { name: 'Integrations', exact: true })).toBeVisible();
  const search = nav.getByRole('searchbox', { name: 'Search settings' });
  expect((await search.boundingBox())?.height).toBeGreaterThanOrEqual(44);
  for (const row of await nav.locator('.nav-row').all()) expect((await row.boundingBox())?.height).toBeGreaterThanOrEqual(44);
  await testInfo.attach('settings-phone', { body: await page.screenshot(), contentType: 'image/png' });

  await search.fill('habits');
  await nav.getByRole('button', { name: 'Agent habits', exact: true }).click();
  await expect(page.getByRole('heading', { level: 1, name: 'Agent habits' })).toBeVisible();
  await page.getByRole('button', { name: 'Back to settings' }).click();
  await expect(nav.getByRole('button', { name: 'Agent habits', exact: true })).toBeVisible();
});

test('diagnostic and rarely changed rows sit inside a collapsed Advanced area per page', async ({ page, openApp }) => {
  await openApp('#settings');
  const dialog = page.getByRole('dialog');
  const nav = dialog.getByRole('navigation', { name: 'Settings sections' });

  // General: Session hibernation starts collapsed under Advanced.
  await expect(dialog.getByText('Session hibernation', { exact: true })).toBeHidden();
  await dialog.locator('details.set-advanced > summary').click();
  await expect(dialog.getByText('Session hibernation', { exact: true })).toBeVisible();

  // Agents: exact limits sit on each agent's card; the raw Arguments preview starts collapsed under Advanced.
  await nav.getByRole('button', { name: 'Agents', exact: true }).click();
  await expect(dialog.getByText('Arguments preview')).toBeHidden();
  // Wait for the provider list: the Terminal agents form (and its Advanced area) can render before it does.
  await expect(dialog.getByRole('button', { name: 'Run setup again' })).toBeVisible();
  await expect(dialog.getByRole('switch', { name: 'Exact Codex limits' })).toBeVisible();
  const toggles = dialog.locator('details.set-advanced > summary');
  await expect(toggles).toHaveCount(1);
  await toggles.nth(0).click();
  await expect(dialog.getByText('Arguments preview')).toBeVisible();

  // Plan price overrides, legacy attachments, and log diagnostics are collapsed.
  await nav.getByRole('button', { name: 'Advanced', exact: true }).click();
  await expect(dialog.getByRole('heading', { name: 'Plans', exact: true })).toBeHidden();
  await expect(dialog.getByRole('heading', { name: 'Chat attachments', exact: true })).toBeHidden();
  await expect(dialog.getByRole('button', { name: 'Re-read', exact: true })).toBeHidden();
  await dialog.locator('details.set-advanced > summary').click();
  await expect(dialog.getByRole('heading', { name: 'Plans', exact: true })).toBeVisible();
  await expect(dialog.getByRole('heading', { name: 'Chat attachments', exact: true })).toBeVisible();
  await expect(dialog.getByRole('button', { name: 'Re-read', exact: true })).toBeVisible();

  // The daily model price download can be turned off, and says how old the list is.
  await expect(dialog.getByText(/^Last changed on .*\d{4}\. Each turn keeps the price of the day it ran\.$/)).toBeVisible();
  const daily = dialog.getByRole('switch', { name: 'Update prices every day' });
  const before = await daily.getAttribute('aria-checked');
  if (await daily.isEnabled()) {
    await daily.click();
    await expect(daily).toHaveAttribute('aria-checked', before === 'true' ? 'false' : 'true');
    await daily.click();
    await expect(daily).toHaveAttribute('aria-checked', before!);
  } else {
    await expect(dialog.getByText('Turned off by NOYCE_AUTO_UPDATE=0 on this computer.')).toBeVisible();
  }

  // Searching for a row inside Advanced opens the collapsed Advanced area on that page.
  const search = nav.getByRole('searchbox', { name: 'Search settings' });
  await search.fill('hibernation');
  await nav.getByRole('button', { name: 'General', exact: true }).click();
  await expect(dialog.getByText('Session hibernation', { exact: true })).toBeVisible();
  await search.fill('exact limits');
  await nav.getByRole('button', { name: 'Agents', exact: true }).click();
  await expect(dialog.getByRole('switch', { name: 'Exact Codex limits' })).toBeVisible();
  await expect(dialog.getByText('Arguments preview')).toBeHidden();
});

test('Linear settings save, verify, and remove the key for the loaded profile', async ({ page, openApp }) => {
  let saved = false;
  const calls: unknown[] = [];
  await page.route('**/api/v1/bots/setup*', (route) => route.fulfill({ json: {
    profile_id: 'work', linear: { key_saved: saved, env_key: false },
  } }));
  await page.route('**/api/v1/bots/secret', (route) => {
    const body = route.request().postDataJSON();
    calls.push(body);
    saved = Boolean(body.value);
    return route.fulfill({ json: { saved } });
  });
  await page.route('**/api/v1/bots/test', (route) => {
    calls.push(route.request().postDataJSON());
    return route.fulfill({ json: { ok: true, message: 'Connected to Linear as @work.' } });
  });
  await openApp('#settings');
  const settings = page.getByRole('dialog');
  await settings.getByRole('button', { name: 'Linear', exact: true }).click();
  await openTokenForm(page);
  const key = settings.getByLabel('Personal API key', { exact: true });
  await expect(key).toHaveAttribute('type', 'password');
  await expect(settings.getByRole('button', { name: 'Test connection' })).toBeDisabled();
  await key.fill('lin_api_test');
  await settings.getByRole('button', { name: 'Save key' }).click();
  await expect(key).toHaveValue('');
  await settings.getByRole('button', { name: 'Test connection' }).click();
  await expect(settings.getByRole('status')).toContainText('Connected to Linear as @work.');
  await expect(settings.getByRole('button', { name: 'Linear', exact: true })).toHaveAccessibleDescription('Connected');
  const screenshotDir = process.env.NOYCE_LINEAR_QA_DIR;
  if (screenshotDir) {
    await mkdir(screenshotDir, { recursive: true });
    await page.screenshot({ path: path.join(screenshotDir, 'linear-connected.png') });
  }
  await settings.getByRole('button', { name: 'Remove key' }).click();
  await page.getByRole('alertdialog').getByRole('button', { name: 'Remove key' }).click();
  await expect(settings.getByText('No key is saved for this profile.')).toBeVisible();
  await expect(settings.getByRole('button', { name: 'Linear', exact: true })).toHaveAccessibleDescription('Not connected');
  expect(calls).toEqual([
    { name: 'linear', value: 'lin_api_test', profile_id: 'work' },
    { kind: 'linear', profile_id: 'work' },
    { name: 'linear', value: '', profile_id: 'work' },
  ]);
});
