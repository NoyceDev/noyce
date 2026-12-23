// What Jake wears comes from the desktop; the app only draws it. One turn when the work changes,
// himself when it is not said, and never the only sign of anything.
import type { Page } from '@playwright/test';
import { type Daemon, startDaemon } from './daemon';
import { expect, test } from './fixtures';

let daemon: Daemon;
const ask = (op: string, more: Record<string, unknown>) => fetch(`${daemon.base}/api/v1/command`, { method: 'POST', headers: { Authorization: `Bearer ${daemon.token}`, 'Content-Type': 'application/json' }, body: JSON.stringify({ type: 'jake', op, ...more }) });
test.beforeAll(async () => { daemon = await startDaemon({ noAgents: true }); await ask('meet', { on: false }); });
test.afterAll(async () => { await daemon.stop(); });

/** The desktop as it would answer while he does something. Answers how to change that. */
async function busy(page: Page, first: Record<string, unknown>) {
  let now = first, flip = false;
  await page.route('**/api/v1/command', async (route) => {
    const body = route.request().postDataJSON() as { type?: string; op?: string };
    if (body.type !== 'jake' || body.op !== 'state') return route.fallback();
    const answer = await route.fetch();
    const { outfit: _real, ...real } = await answer.json() as Record<string, unknown>;
    return route.fulfill({ response: answer, json: { ...real, ...now } });
  });
  await page.goto(`${daemon.base}/?token=${daemon.token}#home`);
  return async (next: Record<string, unknown>) => { now = next; flip = !flip; await ask('settings', { settings: { nudges: flip } }); };
}
const row = (page: Page) => page.getByRole('button', { name: /^Jake/ }).first();
const face = (page: Page) => row(page).locator('.jake-face');

test('he turns once into what he does now, keeps it a while, and what needs the person does not wait', async ({ page }) => {
  const set = await busy(page, { mood: 'working', line: 'Working on NOY-1', outfit: 'builder' });
  await expect(face(page)).toHaveAttribute('data-outfit', 'builder');
  await expect(row(page)).toHaveAccessibleDescription('Working on NOY-1');
  await page.evaluate(() => {
    const it = document.querySelector('.jake-face')!, seen: [string, number][] = [];
    Object.assign(window, { seen });
    new MutationObserver(() => seen.push([(it as HTMLElement).dataset.outfit!, performance.now()])).observe(it, { attributeFilter: ['data-outfit'] });
  });
  const seen = () => page.evaluate(() => (window as unknown as { seen: [string, number][] }).seen);
  await set({ mood: 'working', line: 'Checking NOY-1', outfit: 'reviewer' });
  await expect(face(page)).toHaveAttribute('data-outfit', 'reviewer');
  // Back and forth within moments: only where it ends shows, and only after a while.
  await set({ mood: 'working', line: 'Looking into NOY-1', outfit: 'detective' });
  await expect(row(page)).toHaveAccessibleDescription('Looking into NOY-1');
  await expect(face(page)).toHaveAttribute('data-outfit', 'reviewer');
  await set({ mood: 'working', line: 'Working on NOY-1', outfit: 'builder' });
  await expect(face(page)).toHaveAttribute('data-outfit', 'builder', { timeout: 8000 });
  const [first, second, ...rest] = await seen();
  expect([first[0], second[0], rest]).toEqual(['reviewer', 'builder', []]);
  expect(second[1] - first[1]).toBeGreaterThan(4500);
  await set({ mood: 'waiting', line: 'Needs you for NOY-1', outfit: 'bouncer' });
  await expect(face(page)).toHaveAttribute('data-outfit', 'bouncer', { timeout: 3000 });
  const third = (await seen())[2];
  expect(third[1] - second[1]).toBeLessThan(4500);
  await expect(page.getByRole('button', { name: 'Jake, needs you' }).first()).toBeVisible();
});

test('an older desktop, and clothes this app does not know, leave him as he is', async ({ page }) => {
  const errors: string[] = [];
  page.on('pageerror', (it) => errors.push(it.message));
  const set = await busy(page, { mood: 'working', line: 'Working on NOY-1' });
  await expect(row(page)).toHaveAccessibleDescription('Working on NOY-1');
  await expect(face(page)).toHaveAttribute('data-outfit', 'plain');
  for (const outfit of ['astronaut', 'toString', null, 7]) {
    await set({ mood: 'working', line: `As ${outfit}`, outfit });
    await expect(row(page)).toHaveAccessibleDescription(`As ${outfit}`);
    await expect(face(page)).toHaveAttribute('data-outfit', 'plain');
  }
  expect(errors).toEqual([]);
});

test('with less motion he is simply dressed, and holds still', async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'reduce' });
  const set = await busy(page, { mood: 'watching', line: 'Here when you need me', outfit: 'plain' });
  await expect(face(page)).toHaveAttribute('data-outfit', 'plain');
  await set({ mood: 'working', line: 'Working on NOY-1', outfit: 'builder' });
  await expect(face(page)).toHaveAttribute('data-outfit', 'builder');
  const drawn = () => face(page).evaluate((it) => it.innerHTML);
  const before = await drawn();
  expect(before).not.toContain('scale(0.0');
  await page.waitForTimeout(400);
  expect(await drawn()).toBe(before);
});

test('the phone wears it in the tab bar and in the conversation', async ({ page }) => {
  await page.setViewportSize({ width: 375, height: 812 });
  await busy(page, { mood: 'waiting', line: 'Needs you for NOY-1', outfit: 'bouncer' });
  const tab = page.getByRole('navigation', { name: 'Main' }).getByRole('button', { name: /^Jake ?, needs you$/ });
  await expect(tab.locator('.jake-face')).toHaveAttribute('data-outfit', 'bouncer');
  await tab.click();
  const who = page.locator('.jake-who');
  await expect(who.locator('.jake-face')).toHaveAttribute('data-outfit', 'bouncer');
  await expect(who).toContainText('Needs you for NOY-1');
  // It stands in line with the icons beside it.
  const [his, beside] = await Promise.all([tab.locator('.jake-face').boundingBox(), page.getByRole('navigation', { name: 'Main' }).getByRole('button', { name: 'Tasks' }).locator('svg').boundingBox()]);
  expect(Math.abs(his!.y - beside!.y)).toBeLessThan(1);
});
