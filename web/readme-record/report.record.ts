import { click, hold, mark, openDaemon, test, typeSlow } from './lib';

// Report a problem: the message, optional logs and the redacted preview. Send is never pressed.
test.use({ shape: { width: 960, height: 640 } });
test('report', async ({ page, daemon }) => {
  await openDaemon(page, daemon);
  await click(page, page.getByRole('contentinfo', { name: 'Status' }).getByRole('button', { name: 'Report a problem' }), 900);
  mark();
  await hold(page, 600);
  await page.getByRole('dialog').getByRole('textbox').first().click();
  await typeSlow(page, 'The Git pane looks cut off on my small screen.', 30);
  await hold(page, 500);
  const logs = page.getByRole('dialog').getByRole('checkbox', { name: 'Include Noyce logs' });
  await logs.check().catch(() => {});
  await hold(page, 2000);
});
