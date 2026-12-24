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

test('one tap sends in a chat and closes the keyboard', async ({ page, openApp }) => {
  let started = 0;
  await page.route('**/api/v1/sessions/launch', (route) => { started += 1; return route.fulfill({ json: { session_id: 'phone-1' } }); });
  await page.route(/\/api\/v1\/sessions\/phone-1\//, (route) => route.fulfill({ json: route.request().method() === 'POST' ? { ok: true } : [] }));
  await openApp();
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
  await page.getByRole('button', { name: 'Start chat' }).tap();
  await expect.poll(() => started).toBe(1);
});

test('a button of the message box works with the first tap while the keyboard is open', async ({ page, openApp }) => {
  await openApp();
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
