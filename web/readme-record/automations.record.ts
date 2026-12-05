import { click, hideChrome, hold, mark, openDemo, test } from './lib';

// Automations: scheduled prompts and the runs they produce.
test('automations', async ({ page }) => {
  await openDemo(page);
  await click(page, page.getByRole('button', { name: 'Automations' }).first(), 900);
  await hideChrome(page);
  mark();
  await hold(page, 1800);
  await click(page, page.getByRole('button', { name: 'New scheduled task' }), 2200);
  await page.keyboard.press('Escape');
  await hold(page, 600);
  await click(page, page.getByRole('tab', { name: /Runs/ }), 2200);
  await hold(page, 1200);
});
