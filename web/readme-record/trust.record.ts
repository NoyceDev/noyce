import { click, hideChrome, hold, mark, openDaemon, test } from './lib';

test.use({ shape: { width: 960, height: 600 } });
// Project trust: Ask, Trust edits, Trust fully (with its warning).
test('trust', async ({ page, daemon }) => {
  await openDaemon(page, daemon);
  await page.locator('.chat-row', { hasText: 'saved addresses' }).first().click();
  await hideChrome(page);
  await page.getByRole('button', { name: 'Hide overview' }).click().catch(() => {});
  await hold(page, 500);
  mark();
  await click(page, page.getByRole('button', { name: /^Trust: ask/ }), 1000);
  const group = page.getByRole('dialog').getByRole('radiogroup').first();
  await click(page, page.getByRole('dialog').getByRole('radio', { name: /^Trust edits/ }), 1200);
  await click(page, page.getByRole('dialog').getByRole('radio', { name: /^Trust fully/ }), 2200);
  await hold(page, 600);
});
