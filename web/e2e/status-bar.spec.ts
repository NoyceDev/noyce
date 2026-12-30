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

test('a cost with no known price is never shown as zero, and a partly priced one says so', async ({ page, openApp }) => {
  let timeline = { total_tokens: 1200, total_cost_usd: 0, priced_turns: 0, unpriced_turns: 3, cost_basis: 'unknown', providers: [] as unknown[] };
  await page.route(/\/api\/v1\/report\?range=/, (route) => route.fulfill({ json: { timeline, roi_by_provider: [] } }));
  await page.route('**/api/v1/command', (route) => (route.request().postDataJSON()?.type === 'insights'
    ? route.fulfill({ json: { type: 'insights', timeline, roi_by_provider: [] } }) : route.continue()));
  await openApp();
  await expect(page.getByTestId('today-cost')).toHaveAttribute('title', 'Today: Cost not known, 1.2K tokens');

  timeline = { total_tokens: 1200, total_cost_usd: 1.2, priced_turns: 2, unpriced_turns: 1, cost_basis: 'unknown', providers: [
    { provider: 'Claude Code', total_cost_usd: 1.2, priced_turns: 2, unpriced_turns: 0 },
    { provider: 'Codex', total_cost_usd: 0, priced_turns: 0, unpriced_turns: 1 },
  ] };
  await openApp('#/insights');
  await page.reload();
  await expect(page.getByTestId('today-cost')).toHaveAttribute('title', 'Today: ~$1.20*, 1.2K tokens, 1 turn unpriced');
  const summary = page.getByRole('region', { name: 'Usage summary' });
  await expect(summary).toContainText('~$1.20*');
  await expect(summary.getByTitle('1 turn unpriced')).toBeVisible();
  const agents = page.getByRole('region', { name: 'By agent' });
  await expect(agents.getByRole('row', { name: /Claude Code/ })).toContainText('~$1.20');
  await expect(agents.getByRole('row', { name: /Codex/ })).toContainText('Cost not known');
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

// Many environments (this computer and several WSL distros) each have their own limits row. The
// footer stays one line: past four accounts it shows the account closest to its limit per agent
// and a "+N" button that opens the full list, and never covers the items to its right.
for (const count of [1, 3, 8]) {
  for (const [width, height, label] of [[1280, 800, 'desktop'], [390, 844, 'phone']] as const) {
    test(`the footer stays one line with ${count} limit ${count === 1 ? 'entry' : 'entries'} on ${label}`, async ({ page, openApp }) => {
      await page.setViewportSize({ width, height });
      const providers = ['claude-code', 'codex', 'antigravity'];
      const names: Record<string, string> = { 'claude-code': 'Claude Code', codex: 'Codex', antigravity: 'Antigravity' };
      await page.route('**/api/v1/providers/overview', (route) => route.fulfill({ json: Array.from({ length: count }, (_, i) => {
        const provider = providers[i % providers.length];
        return { provider, display_name: names[provider], plan: null, account: i < providers.length ? null : `WSL: Distro-${i}`, enable_hint: null, headline_window: 0, windows: [win('Weekly', 90 - i * 10)] };
      }) }));
      await openApp();
      const bar = page.getByRole('contentinfo', { name: 'Status' });
      if (label === 'phone') {
        // Phones hide the limits strip (Insights holds them), so nothing can wrap there.
        await expect(bar.locator('.status-agent:visible')).toHaveCount(0);
        return;
      }
      const chips = bar.locator('.status-agent');
      await expect(chips).toHaveCount(count > 4 ? 3 : count);
      const more = bar.locator('.status-more');
      if (count > 4) {
        await expect(more).toHaveText(`+${count - 3}`);
        await expect(more).toHaveAccessibleName(`${count - 3} more accounts with limits. Open Insights for the full list.`);
      } else {
        await expect(more).toHaveCount(0);
      }
      const boxes = await bar.locator('.status-agent, .status-more').evaluateAll((els) => els.map((el) => el.getBoundingClientRect()).map((r) => ({ mid: r.top + r.height / 2, right: r.right })));
      // One line: every chip and the +N button share a vertical centre.
      const mids = boxes.map((b) => b.mid);
      expect(Math.max(...mids) - Math.min(...mids)).toBeLessThanOrEqual(2);
      const barBox = await bar.boundingBox();
      expect(barBox?.height ?? 0).toBeLessThanOrEqual(31);
      const hosts = await bar.locator('.status-hosts').boundingBox();
      if (hosts) expect(Math.max(...boxes.map((b) => b.right))).toBeLessThanOrEqual(hosts.x);
      if (count > 4) {
        await more.click();
        await expect(page).toHaveURL(/insights/i);
      }
    });
  }
}

// Seen on a narrow window with large text: the song sat on top of the third limit, and the chat's top row on top of the Overview.
for (const [width, scale] of [[780, 1], [850, 1], [850, 1.25], [1000, 1.25], [1100, 1]]) {
  test(`nothing overlaps in a ${width}px window at ${scale} text size`, async ({ page, openApp }) => {
    await page.setViewportSize({ width, height: 900 });
    await page.route('**/api/v1/providers/overview', (route) => route.fulfill({ json: ['claude-code', 'codex', 'antigravity', 'opencode'].map((provider) => ({ provider, display_name: provider, plan: null, enable_hint: null, headline_window: 0, windows: [win('Weekly', 0)] })) }));
    await page.route('**/api/v1/command', (route) => (route.request().postDataJSON()?.type !== 'media' ? route.continue() : route.fulfill({ json: { type: 'media', status: {
      supported: true, players: [{ id: 'Spotify.exe', name: 'Spotify' }],
      now: { player: 'Spotify.exe', player_name: 'Spotify', title: 'A song with quite a long name', artist: 'Test Band', album: '', playing: true, position: 30, duration: 200, shuffle: false, repeat: 'off', art: null, can_seek: true },
    } } })));
    await openApp();
    await page.evaluate((n) => document.documentElement.style.setProperty('--text-scale', String(n)), scale);
    const bar = page.getByRole('contentinfo', { name: 'Status' });
    await expect(bar.getByRole('button', { name: /^A song/ })).toBeVisible();
    await expect(bar.locator('.status-pct:visible')).toHaveCount(4);
    const gaps = await bar.locator('.status-agent, .media button, .status-hosts > *').evaluateAll((els) => { const r = els.map((el) => el.getBoundingClientRect()).filter((b) => b.width); return r.slice(1).map((b, i) => Math.round(b.left - r[i].right)).concat(Math.round(innerWidth - r[r.length - 1].right)); });
    expect(Math.min(...gaps), JSON.stringify(gaps)).toBeGreaterThanOrEqual(0);

    await page.locator('.chat-row').first().click();
    await page.getByRole('button', { name: 'Show overview' }).click();
    const overview = page.getByRole('complementary', { name: 'Overview' });
    await expect(overview).toBeVisible();
    // Whatever is drawn along the panel's top edge belongs to the panel.
    expect(await overview.evaluate((el) => { const r = el.getBoundingClientRect(); return [0.05, 0.25, 0.5, 0.75].every((k) => el.contains(document.elementFromPoint(r.left + r.width * k, r.top + 24))); })).toBe(true);
  });
}

test('the hosts list says Runs on is in the folder chip above the message box (#709)', async ({ page, openApp }) => {
  await openApp();
  await page.getByRole('contentinfo', { name: 'Status' }).locator('.status-host-btn').click();
  await expect(page.getByRole('dialog', { name: 'Where agents can run' })).toContainText('Choose one under Runs on in the folder chip above the message box.');
});
