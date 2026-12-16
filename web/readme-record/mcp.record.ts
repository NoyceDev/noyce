import { click, hideChrome, hold, mark, openChat, test } from './lib';

// MCP servers: each chat's Overview shows which servers its agent got from Noyce when it started,
// and why any were left out.
test('mcp', async ({ page }) => {
  await openChat(page);
  await hideChrome(page);
  mark();
  await hold(page, 900);
  await click(page, page.getByRole('button', { name: /^Changes/ }), 500);
  await click(page, page.getByRole('button', { name: /^MCP servers/ }), 1200);
  await page.mouse.wheel(0, 260);
  await hold(page, 2600);
});
