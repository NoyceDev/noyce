import path from 'node:path';
import { test, expect } from './fixtures';

// The footer shows one chip per account with limits, like Insights: an account is never hidden
// because its headline window has no current number, and an old reading is dimmed and says so.

test.beforeEach(async ({ page }) => {
  await page.route('**/app/app.js', (route) => route.fulfill({ path: path.resolve(__dirname, '../../crates/daemon/src/app-ui.js'), contentType: 'text/javascript' }));
  await page.route('**/app/app.css', (route) => route.fulfill({ path: path.resolve(__dirname, '../app-ui/app.css'), contentType: 'text/css' }));
});

const soon = new Date(Date.now() + 3 * 24 * 3600_000).toISOString();
const past = new Date(Date.now() - 3600_000).toISOString();
const win = (label: string, remaining: number | null, extra: Record<string, unknown> = {}) => ({
  label, window_label: label, remaining_pct: remaining, reset_passed: false, resets_at: soon, basis: 'exact', stale: false, ...extra,
});

test('every account with limits gets a footer chip, with dashes for missing numbers and dimmed old readings', async ({ page, openApp }) => {
  await page.route('**/api/v1/providers/overview', (route) => route.fulfill({ json: [
    // Session reset passed: the daemon heads with the weekly window, which has a number.
    { provider: 'claude-code', display_name: 'Claude Code', plan: null, account: 'a@example.com', enable_hint: null, headline_window: 1,
      windows: [win('Session', 40, { reset_passed: true, resets_at: past }), win('Weekly', 92, { stale: true })] },
    { provider: 'claude-code', display_name: 'Claude Code', plan: null, account: 'b@example.com', enable_hint: null, headline_window: 0,
      windows: [win('Weekly', 26)] },
    // A full session must not hide the half-used week: the daemon heads with the weekly window.
    { provider: 'codex', display_name: 'Codex', plan: 'plus', enable_hint: null, headline_window: 1,
      windows: [win('Session', 100), win('Weekly', 67)] },
    // Nothing current at all: the chip still shows, with a dash.
    { provider: 'antigravity', display_name: 'Antigravity', plan: null, enable_hint: null, headline_window: null,
      windows: [win('Weekly', 50, { reset_passed: true, resets_at: past })] },
  ] }));
  await openApp();

  const bar = page.getByRole('contentinfo', { name: 'Status' });
  const chip = (name: RegExp) => bar.getByRole('button', { name });
  await expect(bar.locator('.status-agent')).toHaveCount(4);

  await expect(chip(/^Claude Code \(a@example\.com\): 8% of the weekly limit used\..*may be out of date/)).toBeVisible();
  await expect(chip(/^Claude Code \(a@example\.com\)/)).toHaveClass(/\bstale\b/);
  await expect(chip(/^Claude Code \(b@example\.com\): 74% of the weekly limit used/)).toBeVisible();
  await expect(chip(/^Claude Code \(b@example\.com\)/)).not.toHaveClass(/\bstale\b/);
  await expect(chip(/^Codex: 33% of the weekly limit used/)).toContainText('33%');
  await expect(chip(/^Antigravity: no current reading for the weekly limit/)).toContainText('–');
  await expect(chip(/^Antigravity/)).toHaveClass(/\bstale\b/);
});

test('the footer shows what the computer is playing, controls it, and can be turned off', async ({ page, openApp }) => {
  const sent: Record<string, unknown>[] = [];
  let playing = true;
  await page.route('**/api/v1/command', async (route) => {
    const body = route.request().postDataJSON() as Record<string, unknown>;
    if (body?.type !== 'media') return route.continue();
    if (body.action) sent.push(body);
    if (body.action === 'play_pause') playing = !playing;
    await route.fulfill({ json: { type: 'media', status: {
      supported: true,
      players: [{ id: 'Spotify.exe', name: 'Spotify' }, { id: 'chrome', name: 'Chrome' }],
      now: { player: 'Spotify.exe', player_name: 'Spotify', title: 'Test Song', artist: 'Test Band', album: 'Test LP', playing,
        position: 30, duration: 200, shuffle: false, repeat: 'off', art: null, can_seek: true },
    } } });
  });
  await openApp();

  const bar = page.getByRole('contentinfo', { name: 'Status' });
  await expect(bar.getByRole('button', { name: /^Test Song by Test Band, in Spotify/ })).toBeVisible();
  await bar.getByRole('button', { name: 'Pause' }).click();
  await expect(bar.getByRole('button', { name: 'Play', exact: true })).toBeVisible();
  await bar.getByRole('button', { name: 'Next track' }).click();
  expect(sent.map((b) => b.action)).toEqual(['play_pause', 'next']);

  await bar.getByRole('button', { name: /^Test Song by Test Band/ }).click();
  const pane = page.getByRole('dialog', { name: 'Now playing' });
  await expect(pane).toContainText('Test Band · Test LP');
  await expect(pane.getByRole('slider', { name: 'Position in track' })).toBeEnabled();
  await pane.getByRole('button', { name: 'Shuffle' }).click();
  await pane.getByRole('button', { name: /^Repeat: off/ }).click();
  expect(sent.slice(2)).toEqual([
    expect.objectContaining({ action: 'shuffle', on: true }),
    expect.objectContaining({ action: 'repeat', mode: 'list' }),
  ]);
  await expect(pane.getByRole('combobox', { name: 'Player' })).toBeVisible();
  await page.keyboard.press('Escape');

  await page.evaluate(() => localStorage.setItem('noyce-media-controls', 'false'));
  await page.reload();
  await expect(page.getByRole('contentinfo', { name: 'Status' }).getByRole('button', { name: /Test Song/ })).toHaveCount(0);
});
