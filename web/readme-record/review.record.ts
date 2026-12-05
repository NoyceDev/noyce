import { click, featurePane, hold, mark, openChat, test, typeSlow } from './lib';

// Diff review: open a changed file, comment on a line, send the review to the agent.
test('review', async ({ page }) => {
  await openChat(page, { overview: true });
  await featurePane(page, /src\/checkout\/Che/, 'Diff');
  mark();
  await hold(page, 700);
  await click(page, page.getByRole('button', { name: 'Comment on new line 16' }), 600);
  await typeSlow(page, 'Show the picker only with several saved addresses.', 30);
  await hold(page, 600);
  await click(page, page.getByRole('button', { name: 'Save comment' }), 500);
  await hold(page, 1200);
  await click(page, page.getByRole('button', { name: 'Send', exact: true }), 1200);
  await click(page, page.getByRole('button', { name: /Send \d comments?/ }), 1500);
  await hold(page, 1400);
});
