import path from 'node:path';
import { expect, test } from '@playwright/test';
import { componentFixture } from './component-fixture';

// Settings > Machines > Sign-in sync: a background read and a change in flight together.
let fixture: Awaited<ReturnType<typeof componentFixture>>;
test.beforeAll(async () => { fixture = await componentFixture('fixtures/sign-in-sync.tsx'); });
test.afterAll(async () => { await fixture?.dispose(); });

test('an older answer landing last does not flip the switch back', async ({ page }) => {
  await page.clock.install();
  await page.route('https://sign-in-sync.test/**', (route) => {
    const pathname = new URL(route.request().url()).pathname;
    if (pathname === '/fixture.js') return route.fulfill({ path: fixture.script, contentType: 'text/javascript' });
    if (pathname === '/app.css') return route.fulfill({ path: path.resolve(__dirname, '../app-ui/app.css'), contentType: 'text/css' });
    return route.fulfill({ contentType: 'text/html', body: '<script>window.process={env:{}};</script><link rel="stylesheet" href="/app.css"><div id="root"></div><script src="/fixture.js"></script>' });
  });
  await page.goto('https://sign-in-sync.test/');
  const answer = (i: number, enabled: boolean) => page.evaluate(([n, on]) => (window as unknown as { __held: { answer: (on: boolean) => void }[] }).__held[n as number].answer(on as boolean), [i, enabled]);
  const count = () => page.evaluate(() => (window as unknown as { __held: unknown[] }).__held.length);
  await expect.poll(count).toBe(1);
  await answer(0, false);
  const toggle = page.getByRole('switch', { name: 'Keep agent sign-ins the same on my machines' });
  await expect(toggle).toHaveAttribute('aria-checked', 'false');
  // The 20 s background read starts and is still out when the person turns sync on.
  await page.clock.runFor(20_000);
  await expect.poll(count).toBe(2);
  await toggle.click();
  await expect.poll(count).toBe(3);
  await answer(2, true);
  await expect(toggle).toHaveAttribute('aria-checked', 'true');
  await answer(1, false);
  await page.clock.runFor(500);
  await expect(toggle).toHaveAttribute('aria-checked', 'true');
});
