import { click, hold, hideChrome, mark, openDemo, test } from './lib';

// Limits and fallback: Claude Code is close to its limit, one press moves the chat to Codex.
test('limits', async ({ page }) => {
  await openDemo(page);
  await click(page, page.getByText('Build the checkout flow').first(), 900);
  await hideChrome(page);
  await page.getByRole('button', { name: 'Hide overview' }).click();
  await hold(page, 800);
  mark();
  await hold(page, 1400);
  await click(page, page.getByRole('button', { name: 'Switch to Codex' }), 1600);
  await hold(page, 2600);
});
