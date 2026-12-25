import path from 'node:path';
import AxeBuilder from '@axe-core/playwright';
import { expect, test } from '@playwright/test';
import { componentFixture } from './component-fixture';

// Jake over Remote once he is in the account: a phone that is only signed in reads nothing of
// him, is told in one sentence how to be let in, and does that right there.
let fixture: Awaited<ReturnType<typeof componentFixture>>;
test.beforeAll(async () => { fixture = await componentFixture('fixtures/jake-needs-key.tsx'); });
test.afterAll(async () => { await fixture?.dispose(); });

const NEEDS_KEY = 'Only your devices that have Jake\u2019s key can read him. To add this one, show a code under Computers and phones in Jake\u2019s settings on this device, and type it on a computer that has him.';
const HIS = 'Flaky cart test is ready. Have a look first.';

type Page = import('@playwright/test').Page;
async function open(page: Page, width: number, scheme: 'light' | 'dark', start = '') {
  await page.setViewportSize({ width, height: 780 });
  page.on('pageerror', (error) => { console.error(error.message); });
  await page.emulateMedia({ colorScheme: scheme, reducedMotion: 'reduce' });
  await page.route('https://jake-needs-key.test/**', (route) => {
    const pathname = new URL(route.request().url()).pathname;
    if (pathname === '/fixture.js') return route.fulfill({ path: fixture.script, contentType: 'text/javascript' });
    if (pathname === '/app.css') return route.fulfill({ path: path.resolve(__dirname, '../app-ui/app.css'), contentType: 'text/css' });
    return route.fulfill({ contentType: 'text/html', body: `<!doctype html><html lang="en" data-theme="${scheme}"><meta charset="utf-8"><title>Jake</title><meta name="viewport" content="width=device-width"><script>window.process={env:{}};</script><link rel="stylesheet" href="/app.css"><div id="root"></div><script src="/fixture.js"></script></html>` });
  });
  await page.goto(`https://jake-needs-key.test/?start=${start}`);
}
const fits = (page: Page) => page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth);
const clean = async (page: Page) => expect((await new AxeBuilder({ page }).disableRules(['region', 'page-has-heading-one']).analyze()).violations.map((it) => `${it.id}: ${it.nodes[0].html}`)).toEqual([]);
const asked = (page: Page, type: string) => page.evaluate((name) => (window as unknown as { __requests: Record<string, unknown>[] }).__requests.filter((r) => r.type === name).length, type);

for (const [width, scheme] of [[320, 'light'], [390, 'dark']] as const) {
  test(`a phone without his key is told how to be let in, shows its code there, and reads him once a computer typed it, at ${width} px, ${scheme}`, async ({ page }) => {
    await open(page, width, scheme);
    // In place of the conversation: the one sentence, and the way to his settings.
    await expect(page.getByText(NEEDS_KEY)).toBeVisible();
    await expect(page.getByText(HIS)).toHaveCount(0);
    const settings = page.getByRole('button', { name: 'Jake\u2019s settings' });
    for (const button of [settings, page.getByRole('button', { name: 'Try again' })]) expect((await button.boundingBox())!.height).toBeGreaterThanOrEqual(44);
    expect(await fits(page)).toBe(true);
    await clean(page);
    await page.screenshot({ path: test.info().outputPath(`needs-key-${width}.png`) });

    // By the keyboard too.
    await settings.focus();
    await page.keyboard.press('Enter');
    const his = page.getByRole('region', { name: 'Jake\u2019s settings' });
    // A screen reader hears the sentence; nothing of his settings is shown or can be changed.
    await expect(his.getByRole('status').filter({ hasText: NEEDS_KEY })).toBeVisible();
    await expect(his.getByText('On my phone')).toHaveCount(0);
    await expect(his.getByRole('switch')).toHaveCount(0);
    await expect(his.getByText('This device cannot read Jake yet')).toBeVisible();
    const show = his.getByRole('button', { name: 'Show a code' });
    expect((await show.boundingBox())!.height).toBeGreaterThanOrEqual(44);
    await show.click();
    await expect(his.getByLabel('Code for this device')).toHaveText('M1Q7X-2ABCD-EFGH3-JK4N5');
    expect(await fits(page)).toBe(true);
    await clean(page);
    await page.screenshot({ path: test.info().outputPath(`needs-key-code-${width}.png`), fullPage: true });

    // A computer that has him typed the code. The phone finds out by itself, within seconds.
    await page.evaluate(() => (window as unknown as { __letIn(): void }).__letIn());
    await expect(his.getByText('On my phone')).toBeVisible({ timeout: 10_000 });
    await expect(his.getByText('Changed at your computer.')).toBeVisible();
    await expect(page.getByText(NEEDS_KEY)).toHaveCount(0);
    expect(await fits(page)).toBe(true);
    await his.getByRole('button', { name: 'Back to Jake' }).click();
    await expect(page.getByRole('log', { name: 'Messages' })).toContainText(HIS);
    await expect(page.getByText(NEEDS_KEY)).toHaveCount(0);
  });
}

test('a phone without his key does not ask for him again and again', async ({ page }) => {
  await open(page, 320, 'light');
  await expect(page.getByText(NEEDS_KEY)).toBeVisible();
  const before = await asked(page, 'jake');
  await page.waitForTimeout(3_000);
  // The conversation does not ask in a loop; the settings, when open, look every few seconds.
  expect(await asked(page, 'jake') - before).toBeLessThanOrEqual(2);
});

for (const width of [1440, 320]) {
  test(`at a computer that has his key, On my phone says who can read him then, at ${width} px`, async ({ page }) => {
    await open(page, width, 'light', 'computer');
    const his = page.getByRole('region', { name: 'Jake\u2019s settings' });
    await expect(his.getByText('Text him from your phone. Only your devices that have his key can read him.')).toBeVisible();
    await expect(his.getByText(/Every device that is signed in/)).toHaveCount(0);
    expect(await fits(page)).toBe(true);
  });
}
