import path from 'node:path';
import { expect, test } from './fixtures';
import { type Daemon, startDaemon } from './daemon';

// The agent picker of a new chat lists only agents whose CLI is where the chat runs (#707), and
// says how to install one when none is.

const APP_JS = process.env.NOYCE_E2E_APP_JS || path.resolve(__dirname, '../../crates/daemon/src/app-ui.js');

let daemon: Daemon | undefined;
test.beforeEach(async ({ page }) => {
  await page.route('**/app/app.js', (route) => route.fulfill({ path: APP_JS, contentType: 'text/javascript' }));
});
test.afterEach(async () => { await daemon?.stop(); daemon = undefined; });

async function openPicker(page: import('@playwright/test').Page) {
  await expect(page.locator('.home')).toBeVisible();
  await page.locator('.composer .bar > button[aria-haspopup="menu"]').first().click();
  return page.getByRole('menu', { name: 'Agent' });
}

test('with no agent CLI the picker lists none and gives the install commands and a refresh', async ({ page }) => {
  daemon = await startDaemon({ noAgents: true });
  await page.goto(daemon.consoleUrl);
  const menu = await openPicker(page);
  await expect(menu.getByText('No agent CLI found. Install Claude Code, Codex, Antigravity or OpenCode, then refresh.')).toBeVisible({ timeout: 30000 });
  for (const name of ['Claude Code', 'Codex', 'Antigravity']) await expect(menu.getByRole('menuitemradio', { name: new RegExp(name) })).toHaveCount(0);
  await expect(menu.getByText('npm install -g @openai/codex')).toBeVisible();
  const refreshed = page.waitForResponse((r) => r.url().includes('/api/v1/model-catalog') && r.url().includes('refresh=true'));
  await menu.getByRole('button', { name: 'Refresh' }).click();
  await refreshed;
});

test('with one agent CLI installed the picker lists that agent only', async ({ page }) => {
  // The stand-in is a shell script; Windows runs npm CLIs through node, so this runs on macOS and Linux.
  test.skip(process.platform === 'win32', 'stand-in npm CLI');
  daemon = await startDaemon({ noAgents: true, standIns: ['codex'] });
  await page.goto(daemon.consoleUrl);
  const menu = await openPicker(page);
  await expect(menu.getByRole('menuitemradio', { name: /Codex/ })).toBeVisible({ timeout: 30000 });
  await expect(menu.getByRole('menuitemradio', { name: /^Claude Code/ })).toHaveCount(0);
  await expect(menu.getByRole('menuitemradio', { name: /^Antigravity/ })).toHaveCount(0);
  await expect(menu.getByText(/No agent CLI found/)).toHaveCount(0);
});
