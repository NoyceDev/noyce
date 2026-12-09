import { click, hold, mark, openDemo, test } from './lib';

// Hero: Claude Code, Codex and Antigravity chats side by side, then Claude Code hands off to Codex.
test('parallel', async ({ page }) => {
  await openDemo(page);
  await page.getByText('Build the checkout flow').first().click();
  await hold(page, 900);
  await page.getByRole('button', { name: 'Hide sidebar' }).click();
  await page.getByRole('button', { name: 'Hide overview' }).click();
  await hold(page, 800);
  mark();
  await hold(page, 900);
  await click(page, page.getByRole('button', { name: 'Add pane' }), 600);
  await click(page, page.getByText('Fix flaky cart test · Codex'), 1200);
  await click(page, page.getByRole('button', { name: 'Add pane' }).first(), 600);
  await click(page, page.getByText(/Clean up deploy pipeline · Anti/), 1600);
  await click(page, page.getByRole('button', { name: 'Switch to Codex' }), 1600);
  await hold(page, 2400);
});
