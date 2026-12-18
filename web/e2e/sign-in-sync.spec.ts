import path from 'node:path';
import { expect, test } from '@playwright/test';
import { componentFixture } from './component-fixture';

// Settings > Machines > Sign-in sync: a background read and a change in flight together.
let fixture: Awaited<ReturnType<typeof componentFixture>>;
test.beforeAll(async () => { fixture = await componentFixture('fixtures/sign-in-sync.tsx'); });
test.afterAll(async () => { await fixture?.dispose(); });

type Page = import('@playwright/test').Page;
async function open(page: Page) {
  await page.clock.install();
  await page.route('https://sign-in-sync.test/**', (route) => {
    const pathname = new URL(route.request().url()).pathname;
    if (pathname === '/fixture.js') return route.fulfill({ path: fixture.script, contentType: 'text/javascript' });
    if (pathname === '/app.css') return route.fulfill({ path: path.resolve(__dirname, '../app-ui/app.css'), contentType: 'text/css' });
    return route.fulfill({ contentType: 'text/html', body: '<script>window.process={env:{}};</script><link rel="stylesheet" href="/app.css"><div id="root"></div><script src="/fixture.js"></script>' });
  });
  await page.goto('https://sign-in-sync.test/');
  type Held = { answer: (on: boolean) => void; fail: (message: string) => void }[];
  const answer = (i: number, enabled: boolean) => page.evaluate(([n, on]) => (window as unknown as { __held: Held }).__held[n as number].answer(on as boolean), [i, enabled]);
  const fail = (i: number, message: string) => page.evaluate(([n, m]) => (window as unknown as { __held: Held }).__held[n as number].fail(m as string), [i, message]);
  const count = () => page.evaluate(() => (window as unknown as { __held: unknown[] }).__held.length);
  return { answer, fail, count };
}

test('an older answer landing last does not flip the switch back', async ({ page }) => {
  const { answer, count } = await open(page);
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

// A change can take up to 15 s (an SSH machine or a distro); the 20 s background read must not
// drop its answer or its error when it lands after the read.
for (const outcome of ['answer', 'error'] as const) {
  test(`a slow change keeps its ${outcome} when a background read lands first`, async ({ page }) => {
    const { answer, fail, count } = await open(page);
    await expect.poll(count).toBe(1);
    await answer(0, false);
    const toggle = page.getByRole('switch', { name: 'Keep agent sign-ins the same on my machines' });
    await expect(toggle).toHaveAttribute('aria-checked', 'false');
    await toggle.click();
    await expect.poll(count).toBe(2);
    // The background read comes due while the change is out, and (if it is sent) answers first.
    await page.clock.runFor(20_000);
    if (await count() === 3) await answer(2, false);
    if (outcome === 'answer') {
      await answer(1, true);
      await expect(toggle).toHaveAttribute('aria-checked', 'true');
    } else {
      await fail(1, 'The SSH machine did not answer.');
      await expect(page.getByRole('alert')).toHaveText('The SSH machine did not answer.');
      await expect(toggle).toHaveAttribute('aria-checked', 'false');
    }
  });
}

test('the setting keeps its place while it loads, then reads again soon after a change', async ({ page }) => {
  const { answer, count } = await open(page);
  await expect.poll(count).toBe(1);
  // Before the first answer: the heading and a placeholder row, not nothing.
  await expect(page.getByRole('heading', { name: 'Sign-in sync' })).toBeVisible();
  await expect(page.getByRole('status', { name: 'Loading settings' })).toBeVisible();
  await answer(0, false);
  const toggle = page.getByRole('switch', { name: 'Keep agent sign-ins the same on my machines' });
  await expect(toggle).toHaveAttribute('aria-checked', 'false');
  await toggle.click();
  await expect.poll(count).toBe(2);
  await answer(1, true);
  // The code and the account's note come from a sync that runs after the change: read again in
  // seconds, not at the next 20 s poll.
  await page.clock.runFor(2_000);
  await expect.poll(count).toBe(3);
});

// The reads 2 s and 6 s after a change (and the 20 s poll) clear only their own error: a later
// change's error stays until the next change (#719).
test('a background read after a failed change keeps the change\'s error', async ({ page }) => {
  const { answer, fail, count } = await open(page);
  await expect.poll(count).toBe(1);
  await answer(0, false);
  const toggle = page.getByRole('switch', { name: 'Keep agent sign-ins the same on my machines' });
  await toggle.click();
  await expect.poll(count).toBe(2);
  await answer(1, true);
  await expect(toggle).toHaveAttribute('aria-checked', 'true');
  // A second change fails before the first change's follow-up read comes due.
  await toggle.click();
  await expect.poll(count).toBe(3);
  await fail(2, 'Your account did not answer.');
  await expect(page.getByRole('alert')).toHaveText('Your account did not answer.');
  await page.clock.runFor(2_000);
  await expect.poll(count).toBe(4);
  await answer(3, true);
  await page.clock.runFor(500);
  await expect(page.getByRole('alert')).toHaveText('Your account did not answer.');
  // A failed read does not replace it either; the next change clears it.
  await page.clock.runFor(4_000);
  await expect.poll(count).toBe(5);
  await fail(4, 'Noyce did not answer.');
  await page.clock.runFor(500);
  await expect(page.getByRole('alert')).toHaveText('Your account did not answer.');
  await toggle.click();
  await expect.poll(count).toBe(6);
  await answer(5, false);
  await expect(page.getByRole('alert')).toHaveCount(0);
});

test('a desktop from before sign-in sync is told in words and not asked again', async ({ page }) => {
  const { fail, count } = await open(page);
  await expect.poll(count).toBe(1);
  await fail(0, 'Unsupported remote command');
  await expect(page.getByText('runs a Noyce from before sign-in sync', { exact: false })).toBeVisible();
  await expect(page.getByRole('alert')).toHaveCount(0);
  await page.clock.runFor(60_000);
  expect(await count()).toBe(1);
});
