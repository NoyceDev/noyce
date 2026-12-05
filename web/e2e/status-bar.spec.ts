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
