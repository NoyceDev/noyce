import path from 'node:path';
import { AxeBuilder, test, expect, setTheme } from './fixtures';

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

test('State of a long chat shows the latest of each part, a line for each command', async ({ page, openApp }, testInfo) => {
  const at = '2020-01-01T00:00:00Z';
  const many = <T,>(n: number, one: (i: number) => T) => Array.from({ length: n }, (_, i) => one(i));
  const state = {
    topics: [{ id: 't', label: 'Release' }], current_topic: 0, recorded_since: null,
    requests: many(40, (i) => ({ id: `r${i}`, kind: 'added', state: 'open', text: `request ${i} ${'and also this '.repeat(40)}` })),
    tasks: many(30, (i) => ({ text: `task ${i}`, status: i < 28 ? 'done' : 'open' })),
    tests: many(143, (i) => ({ command: `cd /home/dev/app && cargo test -p shop --lib part_${i} ${'--with-a-long-option '.repeat(8)}`, at, state: 'failing', passed: 3, failed: 1, failing: [], changed_since: [] })),
    failures: many(12, (i) => ({ command: `make ${i}`, at, error: 'no rule '.repeat(60), resolved: false })),
    decisions: many(9, (i) => ({ id: `d${i}`, text: `decision ${i}`, origin: 'user_pinned' })),
    files: many(50, (i) => ({ path: `src/file_${i}.rs`, changes: 1 })),
  };
  await page.route('**/api/v1/command', (route) => route.request().postDataJSON().type === 'chat_state'
    ? route.fulfill({ json: { type: 'chat_state', state, handoff: null } })
    : route.fallback());
  await openApp();
  await page.locator('.chat-row').first().click();
  const overview = page.getByRole('complementary', { name: 'Overview' });
  await overview.getByRole('button', { name: /^State/ }).click();
  const part = (name: string) => overview.locator('.state-part', { has: page.getByRole('heading', { name }) });
  const ran = part('Tests and commands').locator('.state-ran');
  await expect(ran).toHaveCount(10);
  await expect(ran.first()).toContainText(/^cargo test -p shop --lib part_0 /);
  expect((await ran.first().locator('code').boundingBox())!.height).toBeLessThan(24);
  // The latest request comes first, however long the chat is.
  await expect(part('Requests').getByRole('checkbox')).toHaveCount(5);
  await expect(part('Requests').locator('.state-row').first()).toContainText('request 39');
  await expect(part('Tasks')).toContainText('28 done');
  await expect(part('Files changed').locator('.state-line')).toHaveCount(5);
  const body = (await overview.locator('.state-body').boundingBox())!;
  expect(body.height).toBeLessThan(1700);
  await page.screenshot({ path: testInfo.outputPath('state-long.png') });
  await overview.locator('.state-body').screenshot({ path: testInfo.outputPath('state-long-body.png') });
  await part('Tests and commands').getByRole('button', { name: '138 more' }).click();
  await expect(ran).toHaveCount(30);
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
  // Nothing may cover the sheet: a trial click fails when another element would get the tap.
  for (const item of await menu.getByRole('button').all()) await item.click({ trial: true });
  await page.keyboard.press('Escape');
  await expect(menu).toBeHidden();
  await expect(open).toBeFocused();
});

test('nothing cuts off or covers the menu of marks', async ({ page, openApp }, testInfo) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  await openApp();
  await page.locator('.chat-row').first().click();
  const row = page.locator('.chat-scroll .bubble-wrap').last();
  await expect(row).toBeVisible();
  await row.hover();
  await row.locator('.message-marks > summary').click();
  const menu = row.getByRole('group', { name: 'Mark this message' });
  await expect(menu).toBeVisible();
  await page.screenshot({ path: testInfo.outputPath('marks-desktop.png') });
  for (const item of await menu.getByRole('button').all()) await item.click({ trial: true });
  // The list fades at its edge and clips what is drawn in it, so the menu is drawn above the page.
  expect(await menu.evaluate((el) => el.matches(':popover-open'))).toBe(true);
  await page.keyboard.press('Escape');
  await expect(menu).toBeHidden();
});

test('a chat that was handed over says so, with the brief it was given', async ({ page, openApp }) => {
  const at = '2020-01-01T00:00:00Z';
  await page.route(/\/api\/v1\/sessions\/[^/]+\/chat\?/, (route) => route.fulfill({ json: [
    { event_id: 'handoff-prompt', role: 'user', content: 'Continue the work', created_at: at, tool_name: null },
    { event_id: 'later-prompt', role: 'user', content: 'Review the changes', created_at: '2020-01-01T00:10:00Z', tool_name: null },
  ] }));
  await page.route('**/api/v1/command', (route) => route.request().postDataJSON().type === 'chat_handoff'
    ? route.fulfill({ json: { type: 'chat_handoff', handoff: { from: 'Claude Code', to: 'Codex', at, tasks: 2, requests: 1, files: 0, approx_tokens: 900, brief: 'BRIEF TEXT' } } })
    : route.fallback());
  await openApp();
  await page.locator('.chat-row').first().click();
  const notice = page.getByText('Continued from Claude Code: 2 tasks and 1 request carried over.');
  await expect(notice).toBeVisible();
  await page.getByText('View brief').click();
  await expect(page.getByText('BRIEF TEXT')).toBeVisible();
});

test.describe('on a touch screen', () => {
  test.use({ hasTouch: true, isMobile: true, viewport: { width: 390, height: 844 } });

  test('the mark button shows for the message you tap, and every option can be reached', async ({ page, openApp }, testInfo) => {
    await openApp();
    await page.locator('.chat-row:visible').first().tap();
    const bubble = page.locator('.chat-scroll .bubble-wrap').first();
    const marks = bubble.locator('.message-marks');
    await bubble.scrollIntoViewIfNeeded();
    await expect(marks).toHaveCSS('opacity', '0');
    await bubble.locator('.bubble').tap();
    await expect(marks).toHaveCSS('opacity', '1');
    await expect(page.locator('.chat-scroll .reply .message-marks').first()).toHaveCSS('opacity', '0');
    await page.screenshot({ path: testInfo.outputPath('tapped.png') });

    await marks.locator('summary').tap();
    const menu = page.getByRole('group', { name: 'Mark this message' });
    await expect(menu).toBeVisible();
    await menu.evaluate((el) => Promise.all(el.getAnimations().map((a) => a.finished)));
    await page.screenshot({ path: testInfo.outputPath('sheet.png') });
    // A trial tap fails when something else covers the option.
    for (const item of await menu.getByRole('button').all()) await item.tap({ trial: true });
    // The rest of the screen is a backdrop that closes the sheet.
    const sheet = (await menu.boundingBox())!;
    await page.touchscreen.tap(195, Math.round(sheet.y / 2));
    await expect(menu).toBeHidden();

    await bubble.locator('.bubble').tap();
    await expect(marks).toHaveCSS('opacity', '0');
  });
});
