import { expect, test } from './fixtures';

test('Settings > Integrations > Spotify saves Client ID against real daemon and shows redirect URI', async ({ page, openApp }) => {
  await openApp();
  await page.getByRole('button', { name: 'Settings' }).click();
  await page.getByRole('button', { name: 'Spotify', exact: true }).click();

  await expect(page.getByText('Guided setup (Bring Your Own Client ID)')).toBeVisible();
  await expect(page.getByText('/spotify/callback')).toBeVisible();

  const input = page.getByLabel('Spotify Client ID');
  await input.fill('bad');
  await page.getByRole('button', { name: 'Save' }).click();
  await expect(page.getByRole('alert')).toContainText('16 to 64 letters and digits');

  const validId = '0123456789abcdef0123456789abcdef';
  await input.fill(validId);
  await page.getByRole('button', { name: 'Save' }).click();
  await expect(page.getByText('Spotify settings saved.')).toBeVisible();

  // Reload Settings > Spotify to confirm persistence in daemon SQLite
  await page.getByRole('button', { name: 'General', exact: true }).click();
  await page.getByRole('button', { name: 'Spotify', exact: true }).click();
  await expect(page.getByLabel('Spotify Client ID')).toHaveValue(validId);
});

test('Spotify pane shortcuts follow the connection state', async ({ page, openApp }) => {
  let connected = false;
  let statusReads = 0;
  await page.route('**/api/v1/command', (route) => {
    const body = route.request().postDataJSON();
    if (body.type !== 'spotify') return route.fallback();
    if (body.action === 'status') statusReads++;
    return route.fulfill({ json: { type: 'spotify', connected, playback: null, devices: [] } });
  });
  await page.setViewportSize({ width: 1440, height: 900 });
  await openApp();
  await page.locator('.chat-row').first().click();

  const addPane = page.getByRole('button', { name: 'Add pane', exact: true });
  const spotify = page.getByRole('group', { name: 'Add pane' }).getByRole('button', { name: 'Spotify', exact: true });
  await expect.poll(() => statusReads).toBeGreaterThan(0);
  await addPane.click();
  await expect(spotify).toHaveCount(0);
  await addPane.click();

  await page.keyboard.press('Control+Shift+P');
  await page.getByPlaceholder(/Type a command/i).fill('Spotify');
  const library = page.getByText('Spotify: Open library and player', { exact: true });
  await expect(page.getByText(/Spotify: (Open|Switch|Play|Next|Previous)/)).toHaveCount(0);
  connected = true;
  await expect(library).toBeVisible();
  await expect(page.getByText('Spotify: Next track')).toBeVisible();
  await page.keyboard.press('Escape');

  await addPane.click();
  await spotify.click();
  await expect(page.locator('[data-pane="spotify"]')).toBeVisible();
});
