import { test, expect } from '@playwright/test';
import path from 'node:path';
import { componentFixture } from './component-fixture';

let fixture: Awaited<ReturnType<typeof componentFixture>>;
test.beforeAll(async () => { fixture = await componentFixture('fixtures/composer.tsx'); });
test.afterAll(async () => { await fixture?.dispose(); });
test.beforeEach(async ({ page }) => {
  await page.route('http://controls.test/**', (route) => {
    const pathname = new URL(route.request().url()).pathname;
    if (pathname === '/fixture.js') return route.fulfill({ path: fixture.script, contentType: 'text/javascript' });
    if (pathname === '/app.css') return route.fulfill({ path: path.resolve(__dirname, '../app-ui/app.css'), contentType: 'text/css' });
    return route.fulfill({ contentType: 'text/html', body: '<link rel="stylesheet" href="/app.css"><div id="fixture" style="position:fixed;bottom:20px;left:12px;right:12px;max-width:700px;margin:auto"></div><script src="/fixture.js"></script>' });
  });
});

for (const width of [1440, 360]) {
  for (const theme of ['light', 'dark'] as const) {
  test(`compact confirms, keeps the draft and reports delivery at ${width}px in ${theme}`, async ({ page }, testInfo) => {
    await page.emulateMedia({ colorScheme: theme });
    await page.setViewportSize({ width, height: 844 });
    await page.goto('http://controls.test/?compact=yes');
    await page.evaluate(() => (window as any).fixtureConnection('ready'));
    await page.getByPlaceholder('Write a message').fill('Keep my draft');
    // A narrow box folds it away: into Options where there is one, else into More actions.
    const more = page.getByRole('button', { name: /^Options/ });
    if (width === 360) await more.click();
    const compact = page.getByRole('button', { name: 'Compact context', exact: true }).filter({ visible: true });
    await compact.click();
    await expect(page.getByRole('alertdialog')).toBeVisible();
    await expect(page.getByRole('button', { name: 'Cancel', exact: true })).toBeFocused();
    await page.keyboard.press('Escape');
    await expect(page.getByRole('alertdialog')).toHaveCount(0);
    expect(await page.evaluate(() => (window as any).fixtureRequests.filter((r: any) => r.type === 'chat_compact').length)).toBe(0);
    if (width === 360) await more.click();
    await compact.click();
    await page.getByRole('button', { name: 'Compact now', exact: true }).click();
    await expect(page.getByRole('status').filter({ hasText: 'Sending compact command' })).toBeVisible();
    await expect(page.getByRole('status').filter({ hasText: 'Compact command sent' })).toBeVisible();
    await expect(page.getByPlaceholder('Write a message')).toHaveValue('Keep my draft');
    expect(await page.evaluate(() => (window as any).fixtureRequests.filter((r: any) => r.type === 'chat_compact'))).toEqual([{ type: 'chat_compact', session_id: 'chat-a8' }]);
    const bounds = (await (width === 360 ? more : compact).boundingBox())!;
    expect(bounds.x + bounds.width).toBeLessThanOrEqual(width);
    if (width === 360) { expect(bounds.width).toBeGreaterThanOrEqual(44); expect(bounds.height).toBeGreaterThanOrEqual(44); }
    await page.screenshot({ path: testInfo.outputPath('controls.png') });
  });
  }
}

test('compact is hidden when unsupported and disabled while working', async ({ page }) => {
  await page.goto('http://controls.test/?compact=no&noEffort');
  await page.evaluate(() => (window as any).fixtureConnection('ready'));
  await expect(page.getByRole('button', { name: 'Compact context', exact: true })).toHaveCount(0);
  await expect(page.getByRole('button', { name: /^Thinking effort: / })).toHaveCount(0);
  await page.goto('http://controls.test/?compact=yes&running');
  await page.evaluate(() => (window as any).fixtureConnection('ready'));
  await expect(page.getByRole('button', { name: 'Compact context', exact: true })).toBeDisabled();
});

test('compact failure is recoverable and preserves the draft', async ({ page }) => {
  await page.goto('http://controls.test/?compact=yes&failCompact');
  await page.evaluate(() => (window as any).fixtureConnection('ready'));
  await page.getByPlaceholder('Write a message').fill('Unsent draft');
  await page.getByRole('button', { name: 'Compact context', exact: true }).click();
  await page.getByRole('button', { name: 'Compact now', exact: true }).click();
  await expect(page.getByRole('alert').filter({ hasText: 'Agent is busy' })).toBeVisible();
  await expect(page.getByPlaceholder('Write a message')).toHaveValue('Unsent draft');
  await expect(page.getByRole('button', { name: 'Compact context', exact: true })).toBeEnabled();
});

test('Claude effort is sent with the launch and resets when its model changes', async ({ page }) => {
  await page.goto('http://controls.test/');
  await page.evaluate(() => (window as any).fixtureConnection('ready'));
  await page.locator('.composer .bar > button.model-btn:not(.effort-btn)').click();
  await page.getByRole('menuitemradio', { name: 'Claude Code', exact: true }).click();
  await page.getByRole('menuitemradio', { name: 'Claude Code model 1', exact: true }).click();
  await page.getByRole('button', { name: /^Thinking effort: / }).click();
  await page.getByRole('combobox', { name: 'Thinking effort', exact: true }).click();
  await page.getByRole('option', { name: 'Light', exact: true }).click();
  await expect(page.getByRole('dialog', { name: 'Thinking effort' })).toBeHidden();
  await page.getByPlaceholder('Write a message').fill('Fixture message');
  await page.getByRole('button', { name: 'Send', exact: true }).click();
  expect(await page.evaluate(() => (window as any).fixtureSends)).toEqual([
    { agent: 'claude-code', model: 'claude-code-1', text: 'Fixture message', effort: 'low' },
  ]);
  await page.locator('.composer .bar > button.model-btn:not(.effort-btn)').click();
  await page.getByRole('menuitemradio', { name: 'Claude Code model 2', exact: true }).click();
  await expect(page.getByRole('button', { name: /^Thinking effort: / })).toBeVisible();
});

test('Thinking effort opens on its picker and Escape gives focus back to its button (#719)', async ({ page }) => {
  await page.goto('http://controls.test/');
  await page.evaluate(() => (window as any).fixtureConnection('ready'));
  await page.locator('.composer .bar > button.model-btn:not(.effort-btn)').click();
  await page.getByRole('menuitemradio', { name: 'Claude Code', exact: true }).click();
  await page.getByRole('menuitemradio', { name: 'Claude Code model 1', exact: true }).click();
  const trigger = page.getByRole('button', { name: /^Thinking effort: / });
  await trigger.focus();
  await page.keyboard.press('Enter');
  await expect(page.getByRole('combobox', { name: 'Thinking effort', exact: true })).toBeFocused();
  await page.keyboard.press('Escape');
  await expect(page.getByRole('dialog', { name: 'Thinking effort' })).toHaveCount(0);
  await expect(trigger).toBeFocused();
});
