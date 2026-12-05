import { click, hold, mark, openDemo, test } from './lib';

test.use({ shape: { width: 900, height: 600 } });

// Plugins: installed plugins, each with its own switch, update and remove.
test('plugins', async ({ page }) => {
  await openDemo(page);
  await click(page, page.getByRole('button', { name: 'Settings' }).first(), 900);
  await click(page, page.getByRole('button', { name: 'Plugins' }).first(), 900);
  mark();
  await hold(page, 1500);
  await click(page, page.getByRole('button', { name: 'Add a plugin' }), 2200);
  await hold(page, 1500);
});
