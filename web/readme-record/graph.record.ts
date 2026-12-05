import { click, featurePane, hold, mark, openChat, test } from './lib';

// Agent graph: turns, tool calls, subagents and the request waiting for you, filling the screen.
test('graph', async ({ page }) => {
  await openChat(page, { overview: true });
  await featurePane(page, /Agent graph/, 'Resize Chat and Agent graph');
  mark();
  await hold(page, 1200);
  await click(page, page.getByRole('button', { name: /Permission request/ }).first(), 1500);
  await hold(page, 1800);
});
