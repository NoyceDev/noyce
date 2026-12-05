import { click, glide, hideChrome, hold, mark, openDemo, test } from './lib';

// Insights: usage, limits and trust labels.
test('insights', async ({ page }) => {
  await openDemo(page);
  await click(page, page.getByRole('button', { name: 'Insights' }).first(), 900);
  await hideChrome(page);
  mark();
  await hold(page, 1200);
  await click(page, page.getByText('7 days', { exact: true }), 1200);
  await click(page, page.getByText('30 days', { exact: true }), 1200);
  await hold(page, 1200);
});
