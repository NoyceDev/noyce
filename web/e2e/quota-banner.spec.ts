import { expect, test } from './fixtures';

// The warning was as narrow as one letter in a wide chat (#951).
for (const size of [{ width: 1440, height: 900 }, { width: 390, height: 844 }]) {
  test(`the usage warning is as wide as the chat allows, at ${size.width}px`, async ({ page, openApp }) => {
    const soon = new Date(Date.now() + 20 * 60_000).toISOString();
    const card = (provider: string, name: string, left: number, pace: unknown) => ({
      provider, display_name: name, plan: null, headline_window: 0, enable_hint: null,
      windows: [{ label: 'Session', remaining_pct: left, resets_at: new Date(Date.now() + 3 * 3_600_000).toISOString(), stale: false, basis: 'official', pace }],
    });
    await page.route('**/api/v1/providers/overview', (route) => route.fulfill({ json: [
      card('claude-code', 'Claude Code', 12, { stale: false, runs_out_at: soon }),
      card('codex', 'Codex', 80, null),
    ] }));
    // The daemon says which agent to offer.
    await page.route('**/api/v1/command', (route) => (route.request().postDataJSON().type === 'switch_target'
      ? route.fulfill({ json: { type: 'switch_target', agent: 'codex' } }) : route.fallback()));
    // A chat Noyce can write to: the warning is part of the message box.
    await page.route(/\/api\/v1\/sessions\?/, async (route) => {
      const response = await route.fetch();
      const body = await response.json();
      for (const session of body.sessions || []) { session.managed = true; session.state = 'running'; }
      await route.fulfill({ response, json: body });
    });
    await openApp();
    await page.locator('.chat-row').filter({ visible: true }).first().click();
    // Opening a chat in a narrow window closes the overview, so the chat has to be open first.
    await expect(page.locator('.overview')).toBeVisible();
    await page.setViewportSize(size);
    // The open overview takes the whole of a narrow window.
    if (size.width < 700) await page.getByRole('button', { name: 'Back to chat' }).click();
    const banner = page.getByRole('group', { name: 'Usage warning' });
    await expect(banner).toContainText('may run out around');
    const [box, room] = await banner.evaluate((el) => [el.getBoundingClientRect().width, el.parentElement!.clientWidth]);
    expect(box).toBeGreaterThan(Math.min(room, 780) * 0.85);
    expect(box).toBeLessThanOrEqual(Math.min(room, 780) + 1);
    const copy = await banner.locator('.quota-banner-copy').evaluate((el) => el.getBoundingClientRect().width);
    expect(copy).toBeGreaterThan(120);
    expect(await banner.evaluate((el) => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(0);
  });
}
