import path from 'node:path';
import AxeBuilder from '@axe-core/playwright';
import { expect, test } from '@playwright/test';
import { componentFixture } from './component-fixture';

// Jake on a phone while every computer is off: read from the account, kept on the phone, and
// written to there.
let fixture: Awaited<ReturnType<typeof componentFixture>>;
test.beforeAll(async () => { fixture = await componentFixture('fixtures/jake-account.tsx'); });
test.afterAll(async () => { await fixture?.dispose(); });

type Page = import('@playwright/test').Page;
async function open(page: Page, width: number, start = '', scheme: 'light' | 'dark' = 'dark') {
  await page.setViewportSize({ width, height: 780 });
  // A page that breaks says why, not only that nothing is there.
  page.on('pageerror', (error) => { console.error(error.message); });
  await page.emulateMedia({ colorScheme: scheme, reducedMotion: 'reduce' });
  await page.clock.setFixedTime('2026-12-20T12:00:00Z');
  await page.route('https://jake-account.test/**', (route) => {
    const pathname = new URL(route.request().url()).pathname;
    if (pathname === '/fixture.js') return route.fulfill({ path: fixture.script, contentType: 'text/javascript' });
    if (pathname === '/app.css') return route.fulfill({ path: path.resolve(__dirname, '../app-ui/app.css'), contentType: 'text/css' });
    return route.fulfill({ contentType: 'text/html', body: `<!doctype html><html lang="en" data-theme="${scheme}"><meta charset="utf-8"><title>Jake</title><meta name="viewport" content="width=device-width"><script>window.process={env:{}};</script><link rel="stylesheet" href="/app.css"><div id="root"></div><script src="/fixture.js"></script></html>` });
  });
  await page.goto(`https://jake-account.test/?start=${start}`);
}
const fits = (page: Page) => page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth);
const clean = async (page: Page) => expect((await new AxeBuilder({ page }).disableRules(['region', 'page-has-heading-one']).analyze()).violations.map((it) => `${it.id}: ${it.nodes[0].html}`)).toEqual([]);
const shot = (page: Page, name: string) => page.screenshot({ path: test.info().outputPath(`${name}.png`) });

for (const [width, scheme] of [[390, 'dark'], [320, 'light']] as const) {
  test(`he is there with every computer off, and a message waits for one, at ${width} px`, async ({ page }) => {
    await open(page, width, '', scheme);
    const thread = page.getByRole('log', { name: 'Messages' });
    await expect(thread).toContainText('Two things, and NOY-3 waits for you.');
    await expect(thread).toContainText('NOY-1 Add an export is yours now. Shall I start on it?');
    await expect(page.locator('.jake-kept')).toHaveText('From your account. What you write waits for his computer.');
    await expect(page.getByText(/^away/)).toBeVisible();
    // What only a computer can do is not offered: choosing a project, opening a chat.
    await expect(thread.getByRole('button', { name: /project|Open/i })).toHaveCount(0);
    await clean(page);
    await shot(page, `conversation-${width}`);

    await page.getByLabel('Message Jake').fill('Buy oat milk');
    await page.getByRole('button', { name: 'Send', exact: true }).click();
    const mine = page.locator('.jake-row[data-mine]').filter({ hasText: 'Buy oat milk' });
    await expect(mine.locator('.jake-waits')).toHaveText('Waits for his computer');
    await expect.poll(() => page.evaluate(() => (window as unknown as { __inbox(): number }).__inbox())).toBe(1);
    await expect(mine).toHaveCount(1);
    expect(await fits(page)).toBe(true);
    await shot(page, `waits-${width}`);

    // A yes to his draft waits too, and is not asked again.
    await page.getByRole('button', { name: 'Send it' }).last().click();
    await expect(page.getByText('Your answer waits for his computer').first()).toBeVisible();
    await clean(page);
    expect(await fits(page)).toBe(true);
    await shot(page, `answered-${width}`);

    // Behind his name: lists, reminders and tasks, and nothing that only a computer can do.
    await page.locator('.jake-who').click();
    const about = page.getByRole('complementary', { name: 'About Jake' });
    await expect(about).toContainText('Stand-up');
    await expect(about).toContainText('Bread');
    await expect(about.getByLabel('What Jake knows about you')).toHaveValue('Tea, no sugar.');
    await expect(about.getByRole('switch', { name: 'Take on tickets' })).toHaveCount(0);
    await expect(about.getByRole('button', { name: 'Clear chat' })).toHaveCount(0);
    await clean(page);
    expect(await fits(page)).toBe(true);
    await shot(page, `about-${width}`);
  });
}

test('without a network the phone shows what it kept, and the message that waits', async ({ page }) => {
  await open(page, 390);
  await page.getByLabel('Message Jake').fill('Buy oat milk');
  await page.getByRole('button', { name: 'Send', exact: true }).click();
  await expect(page.locator('.jake-waits').filter({ hasText: 'Waits for his computer' })).toHaveCount(1);
  await expect(page.getByRole('log')).toContainText('What is left?');
  await page.goto('https://jake-account.test/?start=offline');
  await expect(page.getByRole('log')).toContainText('What is left?');
  await expect(page.locator('.jake-row[data-mine]').filter({ hasText: 'Buy oat milk' }).locator('.jake-waits')).toHaveText('Waits for his computer');
  // Nothing readable is in the browser's storage.
  const kept = await page.evaluate(() => new Promise<string>((resolve, reject) => {
    const request = indexedDB.open('noyce-jake-account');
    request.onerror = () => reject(request.error);
    request.onsuccess = () => {
      const all = ['rows', 'waiting'].map((name) => request.result.transaction(name).objectStore(name).getAll());
      all[1].onsuccess = () => { setTimeout(() => { request.result.close(); resolve(JSON.stringify(all.map((it) => it.result))); }, 50); };
    };
  }));
  expect(kept.length).toBeGreaterThan(5000);
  expect(kept).not.toMatch(/oat|What is left|Stand-up|Tea/);
});

test('a phone nobody let in is told how, and gets there with one press', async ({ page }) => {
  await open(page, 320, 'stranger', 'light');
  await expect(page.getByText(/This device cannot read Jake by itself yet/)).toBeVisible();
  await clean(page);
  expect(await fits(page)).toBe(true);
  await shot(page, 'stranger-320');
  await page.getByRole('button', { name: /Jake.s settings/ }).click();
  await expect(page.getByText('Settings opened')).toBeVisible();
});
