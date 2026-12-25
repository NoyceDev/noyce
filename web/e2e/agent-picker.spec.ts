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

test('with no agent CLI a new chat shows one setup card with the install commands and a refresh', async ({ page }) => {
  daemon = await startDaemon({ noAgents: true });
  await page.goto(daemon.consoleUrl);
  // Issue #709: the card takes the place of the box and its agent picker.
  const card = page.getByRole('region', { name: 'Set up an agent' });
  await expect(card.getByText('No agent CLI found on this computer. Install Claude Code, Codex, Antigravity or OpenCode.')).toBeVisible({ timeout: 30000 });
  await expect(card.getByText('Select Install to run a command from here, or run it in a terminal, then refresh.')).toBeVisible();
  await expect(page.locator('.home .composer .bar')).toHaveCount(0);
  await expect(card.getByText('npm install -g @openai/codex')).toBeVisible();
  await expect(card.getByRole('button', { name: /^Copy the .*Codex install command$/ })).toBeVisible();
  const refreshed = page.waitForResponse((r) => r.url().includes('/api/v1/model-catalog') && r.url().includes('refresh=true'));
  await card.getByRole('button', { name: 'Refresh' }).click();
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
