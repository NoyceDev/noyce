import path from 'node:path';
import AxeBuilder from '@axe-core/playwright';
import { test, expect, setTheme } from './fixtures';

// The State section and the marks on messages, against the real daemon and its fixture chats.

test.beforeEach(async ({ page }) => {
  await page.route('**/app/app.js', (route) => route.fulfill({ path: path.resolve(__dirname, '../../crates/daemon/src/app-ui.js'), contentType: 'text/javascript' }));
  await page.route('**/app/app.css', (route) => route.fulfill({ path: path.resolve(__dirname, '../app-ui/app.css'), contentType: 'text/css' }));
});

test('marks on messages show in State, can be closed, reopened and removed, and survive a reload', async ({ page, openApp }, testInfo) => {
  await openApp();
  await page.locator('.chat-row').first().click();
  const overview = page.getByRole('complementary', { name: 'Overview' });
  const state = overview.getByRole('button', { name: /^State/ });
  await state.click();

  const mark = async (message: string, action: string) => {
    const row = page.locator(message).first();
    await row.hover();
    await row.locator('.message-marks > summary').click();
    await row.getByRole('button', { name: action }).click();
  };
  await mark('.chat-scroll .bubble-wrap', 'Mark as request');
  await expect(page.getByText('Added to State as an open request.')).toBeVisible();
  const requests = overview.locator('.state-part', { has: page.getByRole('heading', { name: 'Requests' }) });
  const box = requests.getByRole('checkbox').first();
  await expect(box).not.toBeChecked();
  await mark('.chat-scroll .reply', 'Mark as decision');
  const decisions = overview.locator('.state-part', { has: page.getByRole('heading', { name: 'Decisions' }) });
  await expect(decisions).toContainText('Marked by you');

  await setTheme(page, 'light');
  await page.screenshot({ path: testInfo.outputPath('state-light.png') });
  expect((await new AxeBuilder({ page }).include('.state-body').withTags(['wcag2a', 'wcag2aa', 'wcag22aa']).analyze()).violations).toEqual([]);
  await setTheme(page, 'dark');
  await page.screenshot({ path: testInfo.outputPath('state-dark.png') });
  expect((await new AxeBuilder({ page }).include('.state-body').withTags(['wcag2a', 'wcag2aa', 'wcag22aa']).analyze()).violations).toEqual([]);

  await box.click();
  await requests.getByText(/^\d+ done$/).click();
  const closed = requests.locator('details').getByRole('checkbox').first();
  await expect(closed).toBeChecked();
  await page.reload();
  // The section stays open for this chat, and the record is the daemon's.
  await requests.getByText(/^\d+ done$/).click();
  await closed.click();
  await expect(requests.getByText(/^\d+ done$/)).toHaveCount(0);
  await requests.getByRole('button', { name: /^Not a request/ }).first().click();
  await decisions.getByRole('button', { name: /^Remove decision/ }).first().click();
  await expect(decisions).toHaveCount(0);
});

test('a topic is renamed from State', async ({ page, openApp }) => {
  await openApp();
  await page.locator('.chat-row').first().click();
  const overview = page.getByRole('complementary', { name: 'Overview' });
  await overview.getByRole('button', { name: /^State/ }).click();
  await overview.getByRole('button', { name: 'Rename' }).click();
  await overview.getByRole('textbox', { name: 'Topic name' }).fill('Leap day support');
  await overview.getByRole('button', { name: 'Save' }).click();
  await expect(overview.locator('.state-part').first()).toContainText('Leap day support');
});

test('the menu of marks closes with Escape and works on a phone', async ({ page, openApp }, testInfo) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await openApp();
  await page.getByRole('button', { name: /^(Show sidebar|Pin sidebar open|Back to chats)$/ }).click();
  await page.locator('.chat-row:visible').first().click();
  const row = page.locator('.chat-scroll .bubble-wrap').first();
  const open = row.locator('.message-marks > summary');
  await row.scrollIntoViewIfNeeded();
  await open.focus();
  await page.keyboard.press('Enter');
  const menu = row.getByRole('group', { name: 'Mark this message' });
  await expect(menu).toBeVisible();
  const bounds = (await menu.boundingBox())!;
  expect(bounds.x).toBeGreaterThanOrEqual(0);
  expect(bounds.x + bounds.width).toBeLessThanOrEqual(390);
  expect(bounds.y).toBeGreaterThanOrEqual(0);
  await page.screenshot({ path: testInfo.outputPath('marks-phone.png') });
  await page.keyboard.press('Escape');
  await expect(menu).toBeHidden();
  await expect(open).toBeFocused();
});

test('a chat that was handed over says so, with the brief it was given', async ({ page, openApp }) => {
  await page.route('**/api/v1/command', (route) => route.request().postDataJSON().type === 'chat_handoff'
    ? route.fulfill({ json: { type: 'chat_handoff', handoff: { from: 'Claude Code', to: 'Codex', at: '2020-01-01T00:00:00Z', tasks: 2, requests: 1, files: 0, approx_tokens: 900, brief: 'BRIEF TEXT' } } })
    : route.fallback());
  await openApp();
  await page.locator('.chat-row').first().click();
  const notice = page.getByText('Continued from Claude Code: 2 tasks and 1 request carried over.');
  await expect(notice).toBeVisible();
  await page.getByText('View brief').click();
  await expect(page.getByText('BRIEF TEXT')).toBeVisible();
});

test('a large project asks before its code map is made', async ({ page, openApp }) => {
  let state = 'too_large';
  const asked: unknown[] = [];
  await page.route('**/api/v1/**', async (route) => {
    const body = route.request().method() === 'POST' ? route.request().postData() ?? '' : '';
    if (body.includes('"code_map":')) {
      const sent = JSON.parse(body) as { code_map?: boolean; command?: { code_map?: boolean } };
      asked.push(sent.code_map ?? sent.command?.code_map);
      state = 'indexing';
      return route.fulfill({ json: { type: 'chat_state_marked' } });
    }
    if (!body.includes('"chat_state"')) return route.fallback();
    const response = await route.fetch();
    return route.fulfill({ response, json: { ...await response.json(), code_map: { state, files: 61234 } } });
  });
  await openApp();
  await page.locator('.chat-row').first().click();
  const overview = page.getByRole('complementary', { name: 'Overview' });
  await overview.getByRole('button', { name: /^State/ }).click();
  await expect(overview.getByText(/61,234 files, so Noyce asks first/)).toBeVisible();
  await overview.getByRole('button', { name: 'Map it anyway' }).click();
  await expect(overview.getByText(/Being made now/)).toBeVisible();
  expect(asked).toEqual([true]);
});
