import { click, featurePane, hold, mark, openChat, test } from './lib';

// Pull request review: state, checks, conversation, and sending failed checks to the agent.
test('pr', async ({ page }) => {
  await openChat(page, { overview: true });
  await featurePane(page, /Pull request/, 'PR #');
  mark();
  await hold(page, 900);
  await click(page, page.getByRole('tab', { name: /Files/ }), 1500);
  await click(page, page.getByRole('tab', { name: /Checks/ }), 1500);
  await hold(page, 900);
});
