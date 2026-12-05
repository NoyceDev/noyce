import { click, hold, mark, openDaemon, test } from './lib';

test.use({ shape: { width: 960, height: 640 } });
// MCP servers: one list of servers for every chat.
test('mcp', async ({ page, daemon }) => {
  await openDaemon(page, daemon);
  await click(page, page.getByRole('button', { name: 'Settings', exact: true }).first(), 800);
  await click(page, page.getByRole('button', { name: 'MCP servers', exact: true }).first(), 900);
  mark();
  await hold(page, 5500);
});
