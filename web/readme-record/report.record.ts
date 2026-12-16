import { click, hold, mark, openDaemon, test, typeSlow } from './lib';

// Report a problem: the message and the optional logs, each with a redacted preview. Send is never pressed.
test.use({ shape: { width: 960, height: 640 } });
test('report', async ({ page, daemon }) => {
  await openDaemon(page, daemon);
  await click(page, page.getByRole('contentinfo', { name: 'Status' }).getByRole('button', { name: 'Report a problem' }), 900);
  const form = page.getByRole('form', { name: 'Report a problem' });
  await form.waitFor();
  mark();
  await hold(page, 600);
  await click(page, form.getByRole('textbox').first(), 300);
  await typeSlow(page, 'The Git pane looks cut off on my small screen.', 30);
  await hold(page, 500);
  await click(page, form.getByRole('checkbox', { name: 'Include Noyce logs' }), 2000);
});
