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

test('Command Palette lists Spotify actions on desktop', async ({ page, openApp }) => {
  await openApp();
  await page.keyboard.press('Control+Shift+P');
  const search = page.getByPlaceholder(/Type a command/i);
  await search.fill('Spotify');
  await expect(page.getByText('Spotify: Play / Pause')).toBeVisible();
  await expect(page.getByText('Spotify: Next track')).toBeVisible();
  await expect(page.getByText('Spotify: Open player')).toBeVisible();
});
