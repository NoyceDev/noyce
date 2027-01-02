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

// At phone width Settings is a list of pages: this one opens from it, fits the screen, and an app
// with a long name is removed with a button large enough for a finger. What a phone connected to
// the computer is shown is in computer-use-phone.spec.ts.
test('on a narrow screen the page opens from the settings list, and an app is removed', async ({ page }) => {
  await page.setViewportSize({ width: 360, height: 740 });
  await page.goto(`${daemon.consoleUrl}#/settings`);
  await page.getByRole('navigation', { name: 'Settings sections' }).getByRole('group', { name: 'Agents', exact: true }).getByRole('button', { name: 'Computer use', exact: true }).click();
  await expect(page.getByRole('heading', { level: 1, name: 'Computer use' })).toBeVisible();
  for (const list of ['Apps you allowed', 'Apps to look at only', 'Routines']) await expect(page.getByRole('heading', { name: list, exact: true })).toBeVisible();
  const name = 'com.example.averylongprogramnamewithnospacesorhyphensinit.helperservice';
  await page.getByRole('textbox', { name: 'Program name' }).fill(name);
  await page.getByRole('button', { name: 'Add', exact: true }).click();
  const remove = page.getByRole('button', { name: `Remove ${name} from apps to look at only` });
  await expect(remove).toBeVisible();
  expect(await page.evaluate(() => {
    const body = document.querySelector('.set-body')!;
    return document.documentElement.scrollWidth <= innerWidth && body.scrollWidth <= body.clientWidth;
  })).toBe(true);
  expect((await remove.boundingBox())!.height).toBeGreaterThanOrEqual(44);
  await remove.click();
  await page.getByRole('alertdialog', { name: `Allow actions in ${name}?` }).getByRole('button', { name: 'Remove', exact: true }).click();
  await expect(remove).toBeHidden();
  await expect(page.getByRole('heading', { name: 'Apps to look at only' })).toBeFocused();
});

// The two settings that ask less: on only after a warning the person agrees to, off at once.
for (const it of [
  { name: 'Use every app without asking', ask: 'Use every app without asking?', warns: 'This includes terminals, where an agent can run any command', action: 'Use every app without asking', set: 'desktop_allow_all_set' },
  { name: 'Do not ask before steps that cannot be undone', ask: 'Stop asking before steps that cannot be undone?', warns: 'Nothing can take these steps back.', action: 'Stop asking', set: 'desktop_step_questions_set' },
]) test(`"${it.name}" is turned on only after its warning, and off at once`, async ({ page }) => {
  await open(page);
  const one = page.getByRole('switch', { name: it.name, exact: true });
  const note = page.getByRole('note').filter({ hasText: 'Agents in your chats can use every app now.' });
  await expect(one).toHaveAttribute('aria-checked', 'false');
  await expect(note).toHaveCount(0);

  await one.click();
  const ask = page.getByRole('alertdialog', { name: it.ask });
  await expect(ask).toContainText(it.warns);
  await expect(ask.getByRole('button', { name: 'Cancel', exact: true })).toBeFocused();
  await ask.getByRole('button', { name: 'Cancel', exact: true }).click();
  await expect(ask).toBeHidden();
  await expect(one).toHaveAttribute('aria-checked', 'false');
  await reopen(page);
  await expect(one).toHaveAttribute('aria-checked', 'false');

  await one.click();
  const saved = page.waitForResponse((r) => r.url().includes('/api/v1/command') && r.request().postData()?.includes(it.set) === true);
  await ask.getByRole('button', { name: it.action, exact: true }).click();
  expect((await saved).ok()).toBe(true);
  await expect(ask).toBeHidden();
  await expect(one).toHaveAttribute('aria-checked', 'true');
  await reopen(page);
  await expect(one).toHaveAttribute('aria-checked', 'true');
  // With every app allowed, the list of allowed apps says it only matters when this is off.
  await expect(note).toHaveCount(it.set === 'desktop_allow_all_set' ? 1 : 0);

  await one.click();
  await expect(page.getByRole('alertdialog')).toHaveCount(0);
  await expect(one).toHaveAttribute('aria-checked', 'false');
  await reopen(page);
  await expect(one).toHaveAttribute('aria-checked', 'false');
});
