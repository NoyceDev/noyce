// Settings > Computer use: off until the person turns it on, and what they set stays set.
import { type Daemon, startDaemon } from './daemon';
import path from 'node:path';
import { expect, test as base } from './fixtures';

// The console of this checkout, also when the program was built before it.
const test = base.extend({
  page: async ({ page }, use) => {
    await page.route('**/app/app.js', (route) => route.fulfill({ path: path.resolve(__dirname, '../../crates/daemon/src/app-ui.js'), contentType: 'text/javascript' }));
    await use(page);
    await page.unrouteAll({ behavior: 'ignoreErrors' });
  },
});

let daemon: Daemon;
test.beforeAll(async () => { daemon = await startDaemon({ noAgents: true, seed: false }); });
test.afterAll(async () => { await daemon.stop(); });

const SWITCH = 'Let agents use apps on this computer';

const open = (page: import('@playwright/test').Page) => page.goto(`${daemon.consoleUrl}#/settings/computer-use`);
/** A fresh load: the app drops the settings address once it has opened it, so it is asked for again. */
const reopen = async (page: import('@playwright/test').Page) => { await page.reload(); await open(page); };

test('the page sits in the Agents group, with nothing allowed yet', async ({ page }) => {
  await page.goto(`${daemon.consoleUrl}#/settings/Agents`);
  const nav = page.getByRole('navigation', { name: 'Settings sections' });
  await nav.getByRole('group', { name: 'Agents', exact: true }).getByRole('button', { name: 'Computer use', exact: true }).click();
  await expect(page.getByRole('heading', { level: 1, name: 'Computer use' })).toBeVisible();
  await expect(page.getByRole('switch', { name: SWITCH })).toHaveAttribute('aria-checked', 'false');
  await expect(page.getByText('No apps yet.')).toBeVisible();
  await expect(page.getByText('You are asked the first time an agent wants to use one.')).toBeVisible();
  await expect(page.getByText('No routines yet.')).toBeVisible();
});

test('turning it on stays after a reload', async ({ page }) => {
  await open(page);
  const one = page.getByRole('switch', { name: SWITCH });
  // A computer with no screen Noyce can use (a server) says so and keeps the switch off.
  await expect(page.getByText('No routines yet.')).toBeVisible();
  if (await page.getByText(/^Not available (here:|on this computer)/).isVisible()) {
    await expect(one).toBeDisabled();
    return;
  }
  await expect(one).toBeEnabled();
  const saved = page.waitForResponse((r) => r.url().includes('/settings/features') && r.request().method() === 'POST');
  await one.click();
  expect((await saved).ok()).toBe(true);
  await reopen(page);
  await expect(one).toHaveAttribute('aria-checked', 'true');
});

test('the pointer switch stays after a reload', async ({ page }) => {
  await open(page);
  const one = page.getByRole('switch', { name: "Show the agent's pointer" });
  const before = await one.getAttribute('aria-checked');
  const after = before === 'true' ? 'false' : 'true';
  const saved = page.waitForResponse((r) => r.url().includes('/api/v1/command') && r.request().postData()?.includes('desktop_pointer_set') === true);
  await one.click();
  expect((await saved).ok()).toBe(true);
  await reopen(page);
  await expect(one).toHaveAttribute('aria-checked', after);
});

test('an app can be marked look-only and unmarked', async ({ page }) => {
  await open(page);
  await page.getByRole('textbox', { name: 'Program name' }).fill('outlook.exe');
  await page.getByRole('button', { name: 'Add', exact: true }).click();
  const remove = page.getByRole('button', { name: 'Remove outlook.exe from apps to look at only' });
  await expect(remove).toBeVisible();
  await expect(page.getByRole('textbox', { name: 'Program name' })).toHaveValue('');
  await reopen(page);
  // Taking an app off the list loosens protection, so it asks first.
  await remove.click();
  const ask = page.getByRole('alertdialog', { name: 'Allow actions in outlook.exe?' });
  await ask.getByRole('button', { name: 'Remove', exact: true }).click();
  await expect(remove).toBeHidden();
  await expect(page.getByRole('heading', { name: 'Apps to look at only' })).toBeFocused();
});
