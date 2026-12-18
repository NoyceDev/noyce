import { click, hold, mark, openDemo, test } from './lib';

test.use({ shape: { width: 390, height: 844 } });

// Phone remote: the same app on a phone, following a chat and acting on the limit notice.
test('phone', async ({ page }) => {
  await openDemo(page);
  await hold(page, 600);
  mark();
  await hold(page, 1000);
  await click(page, page.getByRole('button', { name: 'Show sidebar' }), 900);
  await click(page, page.getByText('Build the checkout flow').first(), 1600);
  await hold(page, 1200);
  await page.mouse.wheel(0, 400);
  await hold(page, 1400);
  await click(page, page.getByRole('button', { name: 'Switch to Codex' }), 1800);
  await hold(page, 2000);
});
