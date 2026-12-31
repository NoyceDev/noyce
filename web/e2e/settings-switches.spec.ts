// A switch goes where it was pressed, once: never back to what an older answer says in between.
import type { Page } from '@playwright/test';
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

/** Presses a switch and answers everything it showed until `ms` later. */
async function shown(page: Page, name: string, ms = 1500) {
  const one = page.getByRole('switch', { name, exact: true });
  const before = await one.getAttribute('aria-checked');
  await one.evaluate((el) => {
    const w = window as never as { seen: (string | null)[]; watch?: MutationObserver };
    w.watch?.disconnect();
    w.seen = [el.getAttribute('aria-checked')];
    w.watch = new MutationObserver((all) => { for (const it of all) w.seen.push(it.oldValue); w.seen.push(el.getAttribute('aria-checked')); });
    w.watch.observe(el, { attributes: true, attributeFilter: ['aria-checked'], attributeOldValue: true });
  });
  await one.click();
  await expect(one, 'at once').toHaveAttribute('aria-checked', String(before !== 'true'), { timeout: 300 });
  await page.waitForTimeout(ms);
  const seen = await page.evaluate(() => (window as never as { seen: string[] }).seen);
  return seen.filter((it, n) => it !== seen[n - 1]);
}

test('it shows the press at once, also while an older read is still on its way', async ({ page }) => {
  // Reads of these settings are slow: the one from before the press lands after it.
  let slow = false;
  await page.route(/\/api\/v1\/settings\/features/, async (route) => {
    const answer = await route.fetch();
    if (slow && route.request().method() === 'GET') await new Promise((done) => setTimeout(done, 600));
    await route.fulfill({ response: answer });
  });
  await page.goto(`${daemon.consoleUrl}#/settings/Agents`);
  await expect(page.getByRole('switch', { name: 'Suggested messages' })).toBeEnabled();
  slow = true;
  const before = await page.getByRole('switch', { name: 'Suggested messages' }).getAttribute('aria-checked');
  const after = before === 'true' ? 'false' : 'true';
  expect(await shown(page, 'Suggested messages', 2000)).toEqual([before, after]);
});

test('two switches pressed one after the other both stay', async ({ page }) => {
  await page.route(/\/api\/v1\/settings\/features/, async (route) => {
    await new Promise((done) => setTimeout(done, 300));
    await route.continue();
  });
  await page.goto(`${daemon.consoleUrl}#/settings/Agents`);
  const [web, browser] = ['Let agents use the web', 'Let agents control the browser pane'].map((name) => page.getByRole('switch', { name }));
  await expect(web).toBeEnabled();
  const was = await Promise.all([web, browser].map((it) => it.getAttribute('aria-checked')));
  await web.click();
  await browser.click();
  await page.waitForTimeout(1800);
  const now = await Promise.all([web, browser].map((it) => it.getAttribute('aria-checked')));
  expect(now).toEqual(was.map((it) => String(it !== 'true')));
});

test('a change that could not be saved goes back and says so', async ({ page }) => {
  await page.goto(`${daemon.consoleUrl}#/settings/Agents`);
  const one = page.getByRole('switch', { name: 'Suggested messages' });
  await expect(one).toBeEnabled();
  const before = await one.getAttribute('aria-checked');
  await page.route(/\/api\/v1\/settings\/features/, (route) => (route.request().method() === 'POST' ? route.fulfill({ status: 500, body: '{}' }) : route.fallback()));
  await one.click();
  await expect(one).toHaveAttribute('aria-checked', before!);
  await expect(page.locator('.error').first()).toBeVisible();
});
