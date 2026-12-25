import path from 'node:path';
import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';
import { componentFixture } from './component-fixture';

// Two of him met: the person says which one goes on, after reading what happens to the other.
let fixture: Awaited<ReturnType<typeof componentFixture>>;
test.beforeAll(async () => { fixture = await componentFixture('fixtures/jake-keep.tsx'); });
test.afterAll(async () => { await fixture?.dispose(); });

async function open(page: Page, width: number, query: string) {
  await page.setViewportSize({ width, height: 800 });
  await page.route('https://jake-keep.test/**', (route) => {
    const pathname = new URL(route.request().url()).pathname;
    if (pathname === '/fixture.js') return route.fulfill({ path: fixture.script, contentType: 'text/javascript' });
    if (pathname === '/app.css') return route.fulfill({ path: path.resolve(__dirname, '../app-ui/app.css'), contentType: 'text/css' });
    return route.fulfill({ contentType: 'text/html', body: '<!doctype html><html lang="en"><title>Jake</title><script>window.process={env:{}};</script><link rel="stylesheet" href="/app.css"><main id="root" class="set-content"></main><script src="/fixture.js"></script></html>' });
  });
  await page.goto(`https://jake-keep.test/?${query}`);
}
const asked = (page: Page) => page.evaluate(() => (window as unknown as { __requests: { op: string; this: boolean }[] }).__requests.map((it) => [it.op, it.this]));
const fits = (page: Page) => page.evaluate(() => document.documentElement.scrollWidth <= innerWidth);

for (const width of [1280, 320]) {
  test(`one of the two is kept after a question, at ${width} px`, async ({ page }) => {
    await open(page, width, 'start=which');
    await expect(page.getByRole('heading', { name: 'Which Jake do you keep?' })).toBeVisible();
    expect(await fits(page)).toBe(true);
    expect((await new AxeBuilder({ page }).withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa']).analyze()).violations.map((it) => it.id)).toEqual([]);
    await page.screenshot({ path: test.info().outputPath(`which-${width}.png`) });
    await page.getByRole('button', { name: 'Keep this one' }).click();
    const dialog = page.getByRole('alertdialog');
    await expect(dialog).toContainText('is replaced on all your devices');
    await dialog.getByRole('button', { name: 'Cancel' }).click();
    expect(await asked(page)).toEqual([]);
    await page.getByRole('button', { name: 'Keep that one' }).press('Enter');
    await expect(dialog).toContainText('What Jake knows on this computer is replaced');
    await dialog.getByRole('button', { name: 'Keep that one' }).click();
    await expect(page.locator('.set-group')).toHaveCount(0);
    expect(await asked(page)).toEqual([['keep', false]]);
  });
}

test('what does not work is said, and an older copy can be used', async ({ page }) => {
  await open(page, 390, 'start=copy&fails=1');
  await page.getByRole('button', { name: 'Use the copy' }).click();
  await page.getByRole('alertdialog').getByRole('button', { name: 'Use the copy' }).click();
  await expect(page.getByRole('alert')).toHaveText('Noyce cannot reach your account. Check the connection.');
  expect(await asked(page)).toEqual([['keep', true]]);
});

test('a phone only reads it, a move shows how far it is, and nothing is shown for nothing', async ({ page }) => {
  await open(page, 390, 'start=phone');
  await expect(page.getByText('Choose in Noyce on that computer.')).toBeVisible();
  await expect(page.getByRole('button')).toHaveCount(0);
  await open(page, 390, 'start=moving');
  await expect(page.getByText('1200 of 4350 things')).toBeVisible();
  await expect(page.getByRole('progressbar', { name: 'Moving into your account' })).toBeVisible();
  await page.screenshot({ path: test.info().outputPath('moving.png') });
  await open(page, 390, 'start=none');
  await page.waitForFunction(() => document.getElementById('root')!.childElementCount === 0);
  await expect(page.locator('.set-group')).toHaveCount(0);
});
