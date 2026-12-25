import path from 'node:path';
import { expect, test, type Page } from '@playwright/test';
import { componentFixture } from './component-fixture';

// Settings > Jake > Projects ready: what is copied and how much room it takes, what could not be
// and why, and one button that removes the copies after a question.
let fixture: Awaited<ReturnType<typeof componentFixture>>;
test.beforeAll(async () => { fixture = await componentFixture('fixtures/jake-projects.tsx'); });
test.afterAll(async () => { await fixture?.dispose(); });

async function open(page: Page, width: number, start = 'ready') {
  await page.setViewportSize({ width, height: 900 });
  await page.route('https://jake-projects.test/**', (route) => {
    const pathname = new URL(route.request().url()).pathname;
    if (pathname === '/fixture.js') return route.fulfill({ path: fixture.script, contentType: 'text/javascript' });
    if (pathname === '/app.css') return route.fulfill({ path: path.resolve(__dirname, '../app-ui/app.css'), contentType: 'text/css' });
    return route.fulfill({ contentType: 'text/html', body: '<script>window.process={env:{}};</script><link rel="stylesheet" href="/app.css"><div id="root" class="set-content"></div><script src="/fixture.js"></script>' });
  });
  await page.goto(`https://jake-projects.test/?start=${start}`);
}
const asked = (page: Page) => page.evaluate(() => (window as unknown as { __requests: Record<string, unknown>[] }).__requests.flatMap((r) => (r.do ? [r.do] : [])));
const fits = (page: Page) => page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth);

for (const width of [1440, 320]) {
  test(`copies are listed with their size, tried again and removed after a question, at ${width} px`, async ({ page }) => {
    await open(page, width);
    await expect(page.getByText('3 projects, about 1.2 GB')).toBeVisible();
    await expect(page.getByText('shop, api, site')).toBeVisible();
    const large = page.locator('.set-row', { hasText: 'films is not ready' });
    await expect(large).toContainText('larger than 2 GB');
    await expect(large.getByRole('button')).toHaveCount(0);
    expect(await fits(page)).toBe(true);
    await page.screenshot({ path: test.info().outputPath(`ready-${width}.png`), fullPage: true });
    await page.getByRole('button', { name: 'Retry secret' }).click();
    await expect(page.getByText('secret is not ready')).toHaveCount(0);

    await page.getByRole('button', { name: 'Remove these copies' }).click();
    const dialog = page.getByRole('alertdialog');
    await expect(dialog).toContainText('A copy with work that is nowhere else stays.');
    await dialog.getByRole('button', { name: 'Cancel' }).click();
    expect(await asked(page)).toEqual(['again']);
    await page.getByRole('button', { name: 'Remove these copies' }).click();
    await dialog.getByRole('button', { name: 'Remove' }).click();
    // What was kept says why and where it is.
    const kept = page.locator('.set-row', { hasText: 'api was kept' });
    await expect(kept).toContainText('It has commits that were not pushed.');
    const toggle = page.getByRole('switch', { name: 'Copy recent projects to flex-pilot-vcn' });
    await expect(toggle).toHaveAttribute('aria-checked', 'false');
    expect(await fits(page)).toBe(true);
    await toggle.press('Space');
    await expect(toggle).toHaveAttribute('aria-checked', 'true');
    expect(await asked(page)).toEqual(['again', 'remove', 'on']);
  });
}

test('it says what it waits for, and is not there when it means nothing', async ({ page }) => {
  await open(page, 390, 'waits');
  await expect(page.getByRole('status')).toHaveText('Waits until this computer is plugged in.');
  await open(page, 390, 'empty');
  await expect(page.getByRole('status')).toHaveText('Nothing to do here: Jake is on another computer.');
  for (const start of ['alone', 'old']) {
    await open(page, 390, start);
    await expect.poll(() => page.evaluate(() => (window as unknown as { __requests: unknown[] }).__requests.length)).toBeGreaterThan(0);
    await expect(page.locator('.set-group')).toHaveCount(0);
  }
});
