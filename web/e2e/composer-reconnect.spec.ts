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
      await page.locator('.composer .bar > .model-btn[aria-haspopup="menu"]').click();
      await page.getByRole('menuitemradio', { name: new RegExp(`^${name}$`) }).click();
      for (const index of [1, 2]) {
        await page.getByRole('menuitemradio', { name: `${name} model ${index}`, exact: true }).click();
        if (index === 1) await page.locator('.composer .bar > .model-btn[aria-haspopup="menu"]').click();
      }
      const picker = page.locator('.composer .bar > .model-btn[aria-haspopup="menu"]');
      await expect(picker).toContainText(name);
      // A phone has room for a short model name only: a longer one ends in an ellipsis, and the button still says it in full.
      if (width === 390) await expect(picker).toHaveAccessibleName(`${name}: ${name} model 2`);
      else expect(await picker.locator('.ellipsis').first().evaluate((el) => el.clientWidth >= el.scrollWidth)).toBe(true);
    }
    if (width === 390) {
      // One three-dot button by Send: a new chat's Options holds what a narrow box folds away.
      const bar = page.locator('.composer .bar');
      await expect(bar.getByRole('button', { name: 'More actions' })).toHaveCount(0);
      await bar.getByRole('button', { name: /^Options/ }).click();
      await page.getByRole('dialog', { name: 'Options' }).getByRole('button', { name: 'Thinking effort', exact: true }).click();
    } else await page.getByRole('button', { name: /^Thinking effort: / }).click();
    await page.getByRole('combobox', { name: 'Thinking effort', exact: true }).click();
    await page.getByRole('option', { name: 'Light', exact: true }).click();
    await expect(page.getByRole('dialog', { name: 'Thinking effort' })).toBeHidden();
    await page.evaluate(() => (window as unknown as { fixtureConnection(state: string): void }).fixtureConnection('connecting'));
    await page.evaluate(() => (window as unknown as { fixtureConnection(state: string): void }).fixtureConnection('ready'));
    await expect(page.getByRole('button', { name: 'Thinking effort: Light', exact: true, includeHidden: true })).toHaveAttribute('title', 'Thinking effort: Light');
    const providerBounds = (await page.locator('.composer .bar > .model-btn[aria-haspopup="menu"]').boundingBox())!;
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
  await page.locator('.composer .bar > .model-btn[aria-haspopup="menu"]').click();
  await expect(page.getByRole('menuitemradio', { name: 'Codex model 1', exact: true })).toBeVisible();
});

for (const width of [320, 390, 760]) {
  for (const variant of ['', '?phone&compact=yes']) {
  test(`keyboard composer keeps controls on one row at ${width}px ${variant}`, async ({ page }) => {
    await page.setViewportSize({ width, height: 360 });
    await page.goto(`http://composer.test/${variant}`);
    await page.evaluate(() => (window as unknown as { fixtureConnection(state: string): void }).fixtureConnection('ready'));
    await page.getByPlaceholder('Write a message').fill('A long draft\n'.repeat(30));
    const bar = page.locator('.composer .bar');
    const buttons = await bar.locator(':scope > button:visible').evaluateAll((els) => els.map((el) => el.getBoundingClientRect().toJSON()));
    expect(new Set(buttons.map((b) => Math.round(b.y + b.height / 2))).size).toBe(1);
    expect((await page.getByPlaceholder('Write a message').boundingBox())!.height).toBeLessThanOrEqual(120);
    expect(await bar.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
  });
  }
}

test('limits use used quota and keep reset and run-out times', async ({ page }) => {
  await page.goto('http://composer.test');
  await page.evaluate(() => (window as unknown as { fixtureConnection(state: string): void }).fixtureConnection('ready'));
  await page.locator('.composer .bar > .model-btn[aria-haspopup="menu"]').click();
  await page.getByRole('menuitem', { name: 'Limits for every agent' }).click();
  await expect(page.getByText('25% used', { exact: true })).toBeVisible();
  await expect(page.getByText('Not reported', { exact: true })).toBeVisible();
  const row = page.locator('.lp-row').first();
  await expect(row).toContainText('Resets');
  await expect(row).toContainText('Runs out');
  expect(await row.locator('.meter > span').evaluate((el) => (el as HTMLElement).style.width)).toBe('25%');
});

test('draft and three selected files survive picker return, reconnect and a failed send', async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 500 });
  await page.goto('http://composer.test/?phone&failSend');
  const draft = page.getByPlaceholder('Write a message');
  await draft.fill('Keep these screenshots');
  await page.locator('input[type="file"]').setInputFiles(['one', 'two', 'three'].map((name) => ({ name: `${name}.txt`, mimeType: 'text/plain', buffer: Buffer.from(name) })));
  await page.evaluate(() => {
    document.dispatchEvent(new Event('visibilitychange'));
    window.dispatchEvent(new Event('pageshow'));
    (window as unknown as { fixtureConnection(state: string): void }).fixtureConnection('ready');
  });
  await expect(draft).toHaveValue('Keep these screenshots');
  await expect(page.locator('.attachment')).toHaveCount(3);
  await page.getByRole('button', { name: 'Send', exact: true }).evaluate((el) => { (el as HTMLButtonElement).click(); (el as HTMLButtonElement).click(); });
  await expect(draft).toHaveValue('Keep these screenshots');
  await expect(page.locator('.attachment')).toHaveCount(3);
  expect(await page.evaluate(() => (window as unknown as { fixtureSends: unknown[] }).fixtureSends.length)).toBe(1);
});
