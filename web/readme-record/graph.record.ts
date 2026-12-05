import { click, featurePane, glide, hold, mark, openChat, test } from './lib';

// Agent graph: a small tree (three Claude Code turns, a Codex handoff, one worker) so the labels stay readable.
test('graph', async ({ page }) => {
  await page.addInitScript(() => { (window as unknown as Record<string, unknown>).__readmeCompactGraph = true; });
  await openChat(page, { overview: true });
  await featurePane(page, /Agent graph/, 'Agent graph');
  const fit = page.getByRole('button', { name: 'Fit', exact: true });
  await click(page, fit, 700);
  mark();
  await hold(page, 500);
  for (const name of [/Turn 11/, /Worker · Codex/]) {
    const node = page.getByRole('button', { name }).first();
    if (await node.count()) await glide(page, node, 500);
  }
  await click(page, page.getByRole('button', { name: 'Zoom out' }), 500);
  await click(page, page.getByRole('button', { name: /Permission request/ }).first(), 900);
  await hold(page, 3200);
});
