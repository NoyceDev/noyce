import { click, hold, mark, openDaemon, tabPane, test, typeSlow } from './lib';

// Git pane on a real throwaway repo: choose the lines to stage, write a message, commit.
test('git', async ({ page, daemon }) => {
  await openDaemon(page, daemon);
  await page.locator('.chat-row', { hasText: 'saved addresses' }).first().click();
  await hold(page, 800);
  await page.getByRole('region', { name: 'Session Git toolbar' }).locator('.st-git-btn').click();
  const pane = page.locator('[data-pane="git"]');
  await pane.waitFor();
  await tabPane(page, 'Git');
  mark();
  await hold(page, 900);
  await click(page, pane.getByRole('button', { name: /Choose lines of src\/checkout\/CheckoutForm.tsx/ }), 1200);
  await click(page, pane.getByRole('button', { name: /Stage/ }).first(), 1000);
  await click(page, pane.getByRole('textbox', { name: 'Commit message' }), 400);
  await typeSlow(page, 'Offer saved addresses first', 35);
  await click(page, pane.getByRole('button', { name: 'Commit', exact: true }), 1400);
  await hold(page, 800);
});
