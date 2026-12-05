import { click, featurePane, hold, mark, openChat, test } from './lib';

// Pull request review: state, checks, conversation, and sending failed checks to the agent.
test('pr', async ({ page }) => {
  await openChat(page, { overview: true });
  await featurePane(page, /Pull request/, /Resize Chat and/);
  mark();
  await hold(page, 1200);
  await click(page, page.getByText('Send new check failures to the agent'), 900);
  await click(page, page.getByRole('tab', { name: /Files/ }), 1400);
  await click(page, page.getByRole('tab', { name: /Checks/ }), 1800);
  await hold(page, 1200);
});
