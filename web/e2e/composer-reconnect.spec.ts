import { test, expect } from '@playwright/test';
import path from 'node:path';
import { componentFixture } from './component-fixture';

let fixture: Awaited<ReturnType<typeof componentFixture>>;
test.beforeAll(async () => { fixture = await componentFixture('fixtures/composer.tsx'); });
test.afterAll(async () => { await fixture?.dispose(); });

test.beforeEach(async ({ page }) => {
  await page.route('http://composer.test/**', (route) => {
    const pathname = new URL(route.request().url()).pathname;
    if (pathname === '/fixture.js') return route.fulfill({ path: fixture.script, contentType: 'text/javascript' });
    if (pathname === '/app.css') return route.fulfill({ path: path.resolve(__dirname, '../app-ui/app.css'), contentType: 'text/css' });
    return route.fulfill({ contentType: 'text/html', body: '<link rel="stylesheet" href="/app.css"><div id="fixture" style="position:fixed;bottom:20px;left:12px;right:12px;max-width:700px;margin:auto"></div><script src="/fixture.js"></script>' });
  });
});

for (const width of [1440, 390]) {
  test(`model choices recover after connecting and fit the composer at ${width}px`, async ({ page }, testInfo) => {
    await page.setViewportSize({ width, height: 844 });
    await page.goto('http://composer.test');
    await expect(page.getByPlaceholder('Write a message')).toBeVisible();
    await expect(page.getByText(/Could not load the model list/)).toHaveCount(0);
    await page.evaluate(() => (window as unknown as { fixtureConnection(state: string): void }).fixtureConnection('ready'));
    await expect(page.getByText(/Could not load the model list/)).toHaveCount(0);
    for (const name of ['Claude Code', 'Codex', 'Antigravity']) {
      await page.locator('.composer .bar > button[aria-haspopup="menu"]').click();
      await page.getByRole('menuitemradio', { name: new RegExp(`^${name}$`) }).click();
      for (const index of [1, 2]) {
        await page.getByRole('menuitemradio', { name: `${name} model ${index}`, exact: true }).click();
        if (index === 1) await page.locator('.composer .bar > button[aria-haspopup="menu"]').click();
      }
      const picker = page.locator('.composer .bar > button[aria-haspopup="menu"]');
      await expect(picker).toContainText(name);
      expect(await picker.locator('.ellipsis').first().evaluate((el) => el.clientWidth >= el.scrollWidth)).toBe(true);
    }
    await page.getByRole('button', { name: 'Select effort', exact: true }).click();
    await page.getByRole('combobox', { name: 'Thinking effort', exact: true }).click();
    await page.getByRole('option', { name: 'Light', exact: true }).click();
    await page.getByRole('button', { name: 'Done', exact: true }).click();
    await page.evaluate(() => (window as unknown as { fixtureConnection(state: string): void }).fixtureConnection('connecting'));
    await page.evaluate(() => (window as unknown as { fixtureConnection(state: string): void }).fixtureConnection('ready'));
    await expect(page.getByRole('button', { name: 'Light', exact: true })).toBeVisible();
    const providerBounds = (await page.locator('.composer .bar > button[aria-haspopup="menu"]').boundingBox())!;
    const attachBounds = (await page.getByRole('button', { name: 'Attach files', exact: true }).boundingBox())!;
    expect(Math.abs(providerBounds.y + providerBounds.height / 2 - attachBounds.y - attachBounds.height / 2)).toBeLessThan(1);
    await page.locator('input[type="file"]').setInputFiles({ name: 'Screenshot_2026-12-04-12-51-39-314_dev.gnomcode.app.jpg', mimeType: 'image/jpeg', buffer: Buffer.from('fixture') });
    const remove = page.getByRole('button', { name: /^Remove Screenshot/ });
    const bounds = (await remove.boundingBox())!;
    expect(bounds.x + bounds.width).toBeLessThanOrEqual(width);
    expect(await page.locator('.attachment').evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
    await page.screenshot({ path: testInfo.outputPath('composer.png') });
  });
}

test('a failed model load clears after reconnecting the same Source', async ({ page }) => {
  await page.goto('http://composer.test');
  await expect(page.getByPlaceholder('Write a message')).toBeVisible();
  await page.evaluate(() => (window as unknown as { fixtureConnection(state: string, host: string, fail: boolean): void }).fixtureConnection('ready', 'one', true));
  await expect(page.getByText(/Could not load the model list: Catalog unavailable/)).toBeVisible();
  await page.evaluate(() => (window as unknown as { fixtureConnection(state: string): void }).fixtureConnection('connecting'));
  await expect(page.getByText(/Could not load the model list/)).toHaveCount(0);
  await page.evaluate(() => (window as unknown as { fixtureConnection(state: string): void }).fixtureConnection('ready'));
  await page.locator('.composer .bar > button[aria-haspopup="menu"]').click();
  await expect(page.getByRole('menuitemradio', { name: 'Codex model 1', exact: true })).toBeVisible();
});
