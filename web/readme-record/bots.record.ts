import { click, hideChrome, hold, mark, openDaemon, test } from './lib';

// Bots: Slack, GitHub and Linear setup in Automations.
test('bots', async ({ page, daemon }) => {
  await openDaemon(page, daemon, '#/automations');
  await hideChrome(page);
  await page.getByRole('heading', { name: 'Automations' }).waitFor();
  mark();
  await hold(page, 600);
  await click(page, page.getByRole('tab', { name: 'Bots' }), 1500);
  await click(page, page.getByRole('button', { name: 'Add a bot' }), 1800);
  await hold(page, 1800);
});
