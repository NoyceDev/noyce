import { test, expect } from '@playwright/test';
import path from 'node:path';
import { componentFixture } from './component-fixture';
let fixture: Awaited<ReturnType<typeof componentFixture>>;
test.beforeAll(async () => { fixture = await componentFixture('fixtures/resume-feedback.tsx'); });
test.afterAll(async () => { await fixture?.dispose(); });
test.beforeEach(async ({ page }) => {
  await page.route('http://resume.test/**', (route) => {
    const pathname = new URL(route.request().url()).pathname;
    if (pathname === '/fixture.js') return route.fulfill({ path: fixture.script, contentType: 'text/javascript' });
    if (pathname === '/app.css') return route.fulfill({ path: path.resolve(__dirname, '../app-ui/app.css'), contentType: 'text/css' });
    return route.fulfill({ contentType: 'text/html', body: '<link rel="stylesheet" href="/app.css"><div id="fixture" style="padding:16px"></div><script src="/fixture.js"></script>' });
  });
});
for (const width of [360, 1440]) for (const theme of ['light', 'dark']) {
  test(`acknowledged arm, reload hydration and cancel ${width} ${theme}`, async ({ page }, info) => {
    await page.setViewportSize({ width, height: 900 });
    await page.goto('http://resume.test/');
    await page.evaluate((value) => { document.documentElement.dataset.theme = value; }, theme);
    await page.getByRole('button', { name: 'Resume when it resets', exact: true }).click();
    await expect(page.getByRole('button', { name: 'Saving...' })).toBeDisabled();
    await expect(page.getByText('Resume armed.', { exact: false })).toHaveCount(0);
    await page.evaluate(() => (window as any).ack());
    await expect(page.getByRole('button', { name: 'Cancel resume' })).toBeVisible();
    await page.reload();
    await expect(page.getByText('Reset time:', { exact: false })).toBeVisible();
    await expect(page.getByRole('button', { name: 'Cancel resume' })).toBeVisible();
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(width);
    await page.screenshot({ path: info.outputPath('resume.png') });
    await page.getByRole('button', { name: 'Cancel resume' }).click();
    await expect(page.getByRole('button', { name: 'Cancelling...' })).toBeDisabled();
    await page.evaluate(() => (window as any).ack());
    await expect(page.getByText('Resume cancelled.', { exact: true })).toBeVisible();
    await page.reload();
    await expect(page.getByText('Resume cancelled.', { exact: true })).toBeVisible();
  });
}
test('request failures and remote reconnect show authoritative outcomes', async ({ page }) => {
  await page.goto('http://resume.test/');
  await page.evaluate(() => (window as any).fail());
  await page.getByRole('button', { name: 'Resume when it resets', exact: true }).click();
  await page.evaluate(() => (window as any).ack());
  await expect(page.getByRole('alert')).toContainText('Refresh Limits');
  await page.evaluate(() => (window as any).transition('resuming', 'Resuming the chat; delivery is not yet confirmed.'));
  await expect(page.getByText('Resuming the chat;', { exact: false })).toBeVisible();
  await expect(page.getByRole('button', { name: 'Cancel resume' })).toHaveCount(0);
  await page.evaluate(() => (window as any).transition('failed', 'Chat could not be reopened. Check the agent login.'));
  await expect(page.getByText('Check the agent login.', { exact: false })).toBeVisible();
  await page.evaluate(() => { (window as any).disconnect(); (window as any).transition('resumed', 'Noyce asked the agent to continue.'); });
  await page.evaluate(() => (window as any).reconnect());
  await expect(page.getByText('Noyce asked the agent to continue.', { exact: true })).toBeVisible();
});
