import path from 'node:path';
import { expect, test } from '@playwright/test';
import { componentFixture } from './component-fixture';

// Jira on a paired phone: listed, opened and linked through Remote commands, with no desktop API.
let fixture: Awaited<ReturnType<typeof componentFixture>>;
test.beforeAll(async () => { fixture = await componentFixture('fixtures/tasks-phone.tsx'); });
test.afterAll(async () => { await fixture?.dispose(); });

test.use({ hasTouch: true, isMobile: true, viewport: { width: 390, height: 844 } });

test('a phone lists Jira issues and starts a linked chat through Remote', async ({ page }) => {
  await page.route('https://tasks-phone.test/**', (route) => {
    const pathname = new URL(route.request().url()).pathname;
    if (pathname === '/fixture.js') return route.fulfill({ path: fixture.script, contentType: 'text/javascript' });
    if (pathname === '/app.css') return route.fulfill({ path: path.resolve(__dirname, '../app-ui/app.css'), contentType: 'text/css' });
    return route.fulfill({ contentType: 'text/html', body: '<script>window.process={env:{}};</script><link rel="stylesheet" href="/app.css"><div id="root"></div><script src="/fixture.js"></script>' });
  });
  await page.goto('https://tasks-phone.test/');
  await expect(page.getByRole('tab', { name: 'Jira' })).toHaveAttribute('aria-selected', 'true');
  await expect(page.getByRole('button', { name: /ENG-42/ })).toContainText('Fix login timeout');
  await expect(page.getByText(/on your computer/)).toHaveCount(0);
  const sent = () => page.evaluate(() => (window as unknown as { __sent: Array<Record<string, unknown>> }).__sent);
  expect((await sent()).find((c) => c.type === 'jira_issues')).toMatchObject({ mine: true });

  await page.getByRole('button', { name: 'Start chat' }).click();
  await expect.poll(async () => (await sent()).some((c) => c.type === 'opened')).toBe(true);
  const all = await sent();
  expect(all.find((c) => c.type === 'launch')).toMatchObject({ folder: '/home/ada/app' });
  expect(all.find((c) => c.type === 'jira_link')).toMatchObject({ session_id: 'chat-1', issue: { key: 'ENG-42', project_key: 'ENG' } });
  expect(String(all.find((c) => c.type === 'send')?.text)).toContain('ENG-42: Fix login timeout');
});
