import { click, featurePane, hold, mark, openChat, test } from './lib';

// Workers: hand parts of a job to other agents, each in its own worktree.
test('workers', async ({ page }) => {
  await openChat(page, { overview: true });
  await featurePane(page, /^Workers/, /Resize Chat and/);
  mark();
  await hold(page, 1500);
  await click(page, page.getByRole('button', { name: 'New plan' }), 1800);
  await hold(page, 1500);
});
