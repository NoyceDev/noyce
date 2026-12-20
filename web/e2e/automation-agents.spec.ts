import path from 'node:path';
import { expect, test } from '@playwright/test';
import { componentFixture } from './component-fixture';

let fixture: Awaited<ReturnType<typeof componentFixture>>;
test.beforeAll(async () => { fixture = await componentFixture('fixtures/automation-agents.tsx'); });
test.afterAll(async () => { await fixture?.dispose(); });

for (const width of [1440, 390]) {
  test(`automation agent choices and permissions at ${width}px`, async ({ page }) => {
    await page.setViewportSize({ width, height: 900 });
    await page.route('https://automation-agents.test/**', (route) => {
      const pathname = new URL(route.request().url()).pathname;
      if (pathname === '/fixture.js') return route.fulfill({ path: fixture.script, contentType: 'text/javascript' });
      if (pathname === '/app.css') return route.fulfill({ path: path.resolve(__dirname, '../app-ui/app.css'), contentType: 'text/css' });
      return route.fulfill({ contentType: 'text/html', body: '<meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><script>window.process={env:{}};</script><link rel="stylesheet" href="/app.css"><div id="root"></div><script src="/fixture.js"></script>' });
    });
    await page.goto('https://automation-agents.test/');
    await page.getByRole('button', { name: 'New scheduled task', exact: true }).click();
    for (const name of ['OpenCode', 'Aider', 'Nightly checks (CLI profile)']) {
      await page.getByRole('combobox', { name: 'Agent', exact: true }).click();
      await page.getByRole('option', { name, exact: true }).click();
      await expect(page.getByText(/Uses this agent.s own permission defaults/)).toBeVisible();
    }
    await expect(page.getByRole('combobox', { name: 'Model', exact: true })).toHaveCount(0);
    await page.getByLabel('Task name', { exact: true }).fill('Nightly checks');
    await page.getByLabel('Project folder', { exact: true }).fill('/srv/app');
    await page.getByLabel('What should the agent do?', { exact: true }).fill('Run tests');
    await page.screenshot({ path: test.info().outputPath(`automation-${width}.png`), fullPage: true });
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
    await page.getByRole('button', { name: 'Save task', exact: true }).click();
    await expect.poll(() => page.evaluate(() => (window as unknown as { __sent: Record<string, unknown>[] }).__sent.find((r) => r.type === 'automation_job_create')?.agent)).toBe('cli:nightly');
  });
}
