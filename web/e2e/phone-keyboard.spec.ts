import type { Locator, Page } from '@playwright/test';
import { expect, test } from './fixtures';

// On a phone the keyboard is open while a text box has the focus. A tap on Send took the focus from
// the box first, the tabs came back under it, and Send was no longer where the finger was.
test.use({ hasTouch: true, isMobile: true, viewport: { width: 390, height: 844 }, claudeInstalled: true });

/** A finger where the button is now, not where it is once the page has settled. */
async function tapOnce(page: Page, button: Locator): Promise<void> {
  await expect(button).toBeVisible();
  const at = (await button.boundingBox())!;
  await page.touchscreen.tap(at.x + at.width / 2, at.y + at.height / 2);
}

/** Every message the page sends, by its command. The daemon never gets them. */
async function sent(page: Page): Promise<Record<string, unknown>[]> {
  const all: Record<string, unknown>[] = [];
  await page.route('**/api/v1/**', async (route) => {
    const body = route.request().method() === 'POST' ? route.request().postData() ?? '' : '';
    if (!body.includes('from the phone')) return route.fallback();
    all.push(JSON.parse(body) as Record<string, unknown>);
    await route.fulfill({ json: { ok: true, status: 'queued', type: 'ok' } });
  });
  return all;
}

// Touching his message box wakes his agent, which is a real one.
test.beforeEach(async ({ page }) => {
  await page.route('**/api/v1/command', (route) => ((route.request().postData() ?? '').includes('"wake"') ? route.fulfill({ json: { type: 'jake', data: {} } }) : route.fallback()));
});

test('one tap sends in a chat and closes the keyboard', async ({ page, openApp }) => {
  let started = 0;
  await page.route('**/api/v1/sessions/launch', (route) => { started += 1; return route.fulfill({ json: { session_id: 'phone-1' } }); });
  await page.route(/\/api\/v1\/sessions\/phone-1\//, (route) => route.fulfill({ json: route.request().method() === 'POST' ? { ok: true } : [] }));
  await openApp('#/home');
  const box = page.locator('.composer textarea');
  await box.tap();
  // Answered by the box itself, so the page stays as it is.
  await box.fill('!ls');
  await tapOnce(page, page.locator('.composer .send'));
  await expect(page.getByText('It was not sent.')).toBeVisible();
  await expect(box).not.toBeFocused();
  await box.tap();
  await box.fill('hello from the phone');
  await tapOnce(page, page.locator('.composer .send'));
  // The first chat of a project asks this before it starts.
  // On a small phone the question is taller than the screen.
  await page.setViewportSize({ width: 360, height: 560 });
  await page.getByRole('button', { name: 'Start chat' }).tap();
  await expect.poll(() => started).toBe(1);
});

test('a button of the message box works with the first tap while the keyboard is open', async ({ page, openApp }) => {
  await openApp('#/home');
  await page.locator('.composer textarea').tap();
  await tapOnce(page, page.locator('.composer .options-btn'));
  await expect(page.getByRole('dialog', { name: 'Options' })).toBeVisible();
});

test('one tap sends to Jake and closes the keyboard, and so does Enter', async ({ page, daemon, openApp }) => {
  await fetch(`${daemon.base}/api/v1/command`, { method: 'POST', headers: { Authorization: `Bearer ${daemon.token}`, 'Content-Type': 'application/json' }, body: JSON.stringify({ type: 'jake', op: 'meet', on: false }) });
  await openApp('#jake');
  const all = await sent(page);
  const box = page.getByRole('textbox', { name: 'Message Jake' });
  await box.tap();
  await box.fill('hello from the phone');
  await tapOnce(page, page.getByRole('button', { name: 'Send', exact: true }));
  await expect.poll(() => all.length).toBe(1);
  await expect(box).not.toBeFocused();
  await box.tap();
  await box.fill('more from the phone');
  await box.press('Enter');
  await expect.poll(() => all.length).toBe(2);
  await expect(box).not.toBeFocused();
});

for (const place of ['home', 'chat', 'jake'] as const) {
  test(`the message box glides with the keyboard of the Android app: ${place}`, async ({ page, daemon, openApp }) => {
    await fetch(`${daemon.base}/api/v1/command`, { method: 'POST', headers: { Authorization: `Bearer ${daemon.token}`, 'Content-Type': 'application/json' }, body: JSON.stringify({ type: 'jake', op: 'meet', on: false }) });
    // A chat Noyce runs has a message box.
    await page.route(/\/api\/v1\/sessions\?page=1/, async (route) => {
      const response = await route.fetch();
      const body = await response.json() as { sessions?: { managed?: boolean }[] };
      for (const s of body.sessions ?? []) s.managed = true;
      return route.fulfill({ response, json: body });
    });
    await openApp(place === 'jake' ? '#jake' : '#/home');
    if (place === 'chat') {
      await page.getByRole('navigation', { name: 'Main' }).getByRole('button', { name: 'Home' }).tap();
      await page.locator('.chat-row').first().tap();
      await expect(page.locator('.chat-scroll')).toBeVisible();
    }
    const box = page.locator({ home: '.composer-wrap', chat: '.chat-composer', jake: '.jake-write' }[place]).last();
    await box.locator('textarea').tap();
    await page.waitForTimeout(300);
    const { width, height } = page.viewportSize()!;
    const bottom = async () => { const at = (await box.boundingBox())!; return Math.round(at.y + at.height); };
    // The keyboard comes up over the tabs, and they are gone once it is there.
    const tabs = (await page.locator('.app > .tabs').boundingBox())?.height ?? 0;
    const rest = await bottom() + tabs;
    // What the app does: it says how far and how long, and gives the page its new size at the end.
    const says = (by: number) => page.evaluate((by) => (window as unknown as { noyceKeyboard?(by: number, ms: number, curve: string): boolean }).noyceKeyboard?.(by, 200, 'linear(0, 0.700, 1)') ?? false, by);
    expect(await says(300)).toBe(true);
    await page.waitForTimeout(260);
    expect(Math.abs(await bottom() - (rest - 300))).toBeLessThanOrEqual(1);
    await page.setViewportSize({ width, height: height - 300 });
    await expect.poll(bottom).toBe(rest - 300);
    // Closing, the page is given its size first and lets the box down.
    await box.locator('textarea').evaluate((el) => (el as HTMLElement).blur());
    await page.waitForTimeout(100);
    const up = await bottom();
    expect(await says(-300)).toBe(true);
    await page.setViewportSize({ width, height });
    await expect.poll(bottom).toBeGreaterThan(up + 200);
  });
}
