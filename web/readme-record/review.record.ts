import { click, featurePane, hold, mark, openChat, test, typeSlow } from './lib';

// Diff review: open a changed file, comment on a line, send the review to the agent.
test('review', async ({ page }) => {
  await openChat(page, { overview: true });
  await page.getByRole('button', { name: /src\/checkout\/Che/ }).first().click();
  await hold(page, 800);
  await page.getByRole('button', { name: 'Hide sidebar' }).click();
  await page.getByRole('button', { name: 'Hide overview' }).click();
  const handle = page.getByRole('separator').first();
  const box = await handle.boundingBox();
  if (box) {
    await page.mouse.move(box.x + box.width / 2, box.y + 4);
    await page.mouse.down();
    await page.mouse.move(box.x + box.width / 2, 100, { steps: 15 });
    await page.mouse.up();
  }
  mark();
  await hold(page, 1200);
  await click(page, page.getByRole('button', { name: 'Comment on new line 16' }), 800);
  await typeSlow(page, 'Show the picker only with several saved addresses.', 30);
  await hold(page, 600);
  await click(page, page.getByRole('button', { name: 'Save comment' }), 600);
  await hold(page, 1200);
  await click(page, page.getByRole('button', { name: 'Send', exact: true }), 1800);
  await click(page, page.getByRole('button', { name: /Send \d comments?/ }), 2200);
  await hold(page, 1400);
});
