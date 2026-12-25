import path from 'node:path';
import type { Page } from '@playwright/test';
import { AxeBuilder, expect, setTheme, test } from './fixtures';

// What a turn changed and Edit from here, on a real console with the daemon's answers mocked: the
// daemon's own side has its tests in crates/daemon/src/go_back_tests.rs.

const at = (minute: number) => new Date(Date.UTC(2026, 11, 20, 10, minute)).toISOString();
const event = (event_id: string, role: string, content: string, minute: number) => ({ event_id, role, content, tool_name: null, created_at: at(minute), status: null, seq: minute + 1 });
const FIRST = [event('e1', 'user', 'Add a login page', 0), event('e2', 'assistant', 'The login page is there.', 1)];
const SECOND = [event('e3', 'user', 'Now make it blue\n\nAttached files:\n- /home/me/blue.png', 5), event('e4', 'assistant', 'It is blue now.', 6)];
const ROW = 'diff --git a/src/login.css b/src/login.css\n--- a/src/login.css\n+++ b/src/login.css\n@@ -1,2 +1,2 @@\n-red\n+blue\n same\n';
const file = (name: string, state: string) => ({ path: name, old_path: null, state, staged: false, unstaged: false, added: 1, removed: state === 'added' ? 0 : 1, binary: false, counted: true });
const LOOK = {
  token: 'seen', count: 3, stay_count: 0, stay: [], left_count: 1, left: ['notes.md'], folder: '', unknown: false, shared: true,
  list: [{ path: 'src/login.css', change: 'changes', later: true }, { path: 'src/old.css', change: 'returns', later: false }, { path: 'src/blue.css', change: 'goes', later: false }],
};

type Mock = { files: unknown; why?: string; asked: Record<string, unknown>[]; sent: string[]; back: boolean; refuse?: string };

/** The console as it is in this checkout, whatever the program under test has built in. */
async function useBuiltConsole(page: Page) {
  await page.route('**/app/app.js', (route) => route.fulfill({ path: path.resolve(__dirname, '../../crates/daemon/src/app-ui.js'), contentType: 'text/javascript' }));
  await page.route('**/app/app.css', (route) => route.fulfill({ path: path.resolve(__dirname, '../app-ui/app.css'), contentType: 'text/css' }));
}

async function openChat(page: Page, openApp: (hash?: string) => Promise<void>, more: Partial<Mock> = {}): Promise<Mock> {
  const mock: Mock = { files: LOOK, asked: [], sent: [], back: false, ...more };
  await useBuiltConsole(page);
  let id = '';
  await page.route(/\/api\/v1\/sessions(\?.*)?$/, async (route) => {
    const response = await route.fetch();
    const body = await response.json();
    for (const row of (Array.isArray(body) ? body : body.sessions) || []) { id ||= row.id; row.managed = true; row.status = 'idle'; row.live = { state: 'idle' }; }
    await route.fulfill({ response, json: body });
  });
  const shown = () => (mock.back ? [...FIRST, ...mock.sent.map((text, n) => event(`n${n}`, 'user', text, 10 + n))] : [...FIRST, ...SECOND]);
  await page.route(/\/api\/v1\/sessions\/[^/]+\/chat\?/, (route) => {
    const limit = Number(new URL(route.request().url()).searchParams.get('limit') ?? 200);
    const before = new URL(route.request().url()).searchParams.get('before');
    return route.fulfill({ json: before ? [] : shown().slice(-limit) });
  });
  await page.route(/\/api\/v1\/sessions\/[^/]+\/prompt$/, (route) => {
    mock.sent.push(route.request().postDataJSON().text);
    return route.fulfill({ json: { status: 'sent' } });
  });
  await page.route('**/api/v1/command', (route) => {
    const body = route.request().postDataJSON();
    const reply = (json: Record<string, unknown>) => { mock.asked.push(body); return route.fulfill({ json: { type: body.type, session_id: body.session_id, ...json } }); };
    const turn = (event_id: string, files: number, extra = {}) => ({ id: `t-${event_id}`, event_id, ended_at: at(event_id === 'e1' ? 2 : 7), files, added: 3, removed: 1, note: null, shared: false, ...extra });
    if (body.type === 'chat_turns') {
      return reply({
        turns: mock.back ? [turn('e1', 2)] : [turn('e1', 2), turn('e3', 3, { shared: true })],
        versions: mock.back ? [{ id: 'back-1', at: at(9), after_event: 'e2', messages: 2, undo: true }] : [],
      });
    }
    if (body.type === 'turn_diff') return reply({ turn: body.turn, diff: ROW, truncated: false, files: [file('src/login.css', 'modified')], shared: true });
    if (body.type === 'go_back_look') return reply({ files: mock.files, why: mock.why });
    if (body.type === 'go_back') {
      if (mock.refuse) { mock.asked.push(body); return route.fulfill({ json: { type: 'error', message: mock.refuse } }); }
      mock.back = true;
      return reply({ chat: 'c', version: 'back-1', files: body.files ? 3 : 0, undo: Boolean(body.files) });
    }
    if (body.type === 'go_back_undo') return reply({ files: 3, stay: [] });
    if (body.type === 'chat_version') return reply({ id: 'back-1', events: SECOND, before: null });
    return route.fallback();
  });
  // On a phone the list of chats is a closed drawer, so the chat is opened by its address.
  await openApp();
  await expect.poll(() => id).not.toBe('');
  await page.evaluate((chat) => { window.location.hash = `#/chat/${encodeURIComponent(chat)}`; }, id);
  await expect(page.locator('.bubble', { hasText: 'Add a login page' })).toBeVisible();
  return mock;
}

const chatOf = (page: Page) => page.locator('section[data-pane="chat"]');
const boxOf = (page: Page) => chatOf(page).locator('.composer textarea');
async function edit(page: Page, words: string) {
  const bubble = chatOf(page).locator('.bubble-wrap', { hasText: words });
  await bubble.hover();
  await bubble.getByRole('button', { name: 'Edit from here' }).click();
}

test('a finished turn says how many files it changed and opens that turn alone', async ({ page, openApp }) => {
  const mock = await openChat(page, openApp);
  const lines = chatOf(page).locator('.turn-files');
  await expect(lines).toHaveCount(2);
  await expect(lines.first()).toContainText('2 files changed');
  await expect(lines.nth(1)).toContainText('3 files changed while another chat worked here too');
  await lines.nth(1).click();
  const diff = page.locator('[data-pane="diff"]');
  await expect(diff.getByRole('note')).toContainText('Another chat worked here at the same time');
  await expect(diff.locator('.diff-body')).toContainText('blue');
  expect(mock.asked.filter((it) => it.type === 'turn_diff')[0].turn).toBe('t-e3');
  // Only to read: a comment would sit on a line that may be gone.
  await expect(diff.getByRole('button', { name: /^Comment on/ })).toHaveCount(0);
});

test('an edit begun while an earlier message is back in the box returns only what was half-written', async ({ page, openApp }) => {
  const mock = await openChat(page, openApp);
  await boxOf(page).fill('half a thought');
  await boxOf(page).press('ArrowUp');
  await expect(boxOf(page)).toHaveValue('Now make it blue');
  await boxOf(page).press('ArrowUp');
  await expect(boxOf(page)).toHaveValue('Add a login page');
  await edit(page, 'Now make it blue');
  await expect(boxOf(page)).toHaveValue('Now make it blue');
  await boxOf(page).fill('Now make it green');
  await boxOf(page).press('Enter');
  await expect(chatOf(page).locator('.bubble', { hasText: 'Now make it green' })).toBeVisible();
  await expect(chatOf(page).getByRole('group', { name: 'Edit from here' })).toHaveCount(0);
  await expect(boxOf(page)).toHaveValue('half a thought');
  expect(mock.sent).toEqual(['Now make it green\n\nAttached files:\n- /home/me/blue.png']);
});

test('only the chat goes back: the words are edited, sent once, and the rest stays readable', async ({ page, openApp }) => {
  const mock = await openChat(page, openApp);
  await boxOf(page).fill('half a thought');
  await edit(page, 'Now make it blue');
  await expect(boxOf(page)).toHaveValue('Now make it blue');
  await expect(boxOf(page)).toBeFocused();
  const bar = chatOf(page).getByRole('group', { name: 'Edit from here' });
  await expect(bar.getByRole('radio', { name: 'Only the chat' })).toBeChecked();
  await expect(bar).toContainText('Goes with it again: blue.png');
  await bar.getByRole('button', { name: 'Cancel the edit' }).click();
  await expect(bar).toHaveCount(0);
  await expect(boxOf(page)).toHaveValue('half a thought');

  await edit(page, 'Now make it blue');
  await boxOf(page).fill('Now make it green');
  await boxOf(page).press('Enter');
  await expect(chatOf(page).getByText('It is blue now.')).toHaveCount(0);
  await expect(chatOf(page).locator('.bubble', { hasText: 'Now make it green' })).toBeVisible();
  await expect(bar).toHaveCount(0);
  await expect(boxOf(page)).toHaveValue('half a thought');
  expect(mock.asked.filter((it) => it.type === 'go_back').map((it) => [it.event_id, it.files])).toEqual([['e3', null]]);
  expect(mock.sent).toEqual(['Now make it green\n\nAttached files:\n- /home/me/blue.png']);

  const line = chatOf(page).getByRole('button', { name: /^Earlier version of this chat, 2 messages/ });
  await line.click();
  const earlier = chatOf(page).getByRole('group', { name: 'Earlier version of this chat' });
  await expect(earlier).toContainText('It is blue now.');
  await expect(earlier.getByRole('button', { name: 'Edit from here' })).toHaveCount(0);
  await line.click();
  await expect(earlier).toHaveCount(0);
});

test('files go back only after the list was shown and confirmed, and Undo is offered', async ({ page, openApp }, testInfo) => {
  const mock = await openChat(page, openApp);
  await edit(page, 'Now make it blue');
  const bar = chatOf(page).getByRole('group', { name: 'Edit from here' });
  await bar.getByRole('radio', { name: /^The chat and 3 files/ }).check();
  for (const theme of ['light', 'dark']) {
    await setTheme(page, theme);
    await page.screenshot({ path: testInfo.outputPath(`bar-${theme}.png`) });
    expect((await new AxeBuilder({ page }).include('.edit-bar').include('.turn-files').withTags(['wcag2a', 'wcag2aa', 'wcag22aa']).analyze()).violations).toEqual([]);
  }
  await boxOf(page).press('Enter');
  const ask = page.getByRole('alertdialog', { name: 'Put 3 files back?' });
  const files = ask.getByRole('list', { name: 'Files that go back' });
  await expect(files).toContainText('src/login.cssgoes back, and what changed in it since is lost');
  await expect(files).toContainText('src/old.csscomes back');
  await expect(files).toContainText('src/blue.cssis removed');
  await expect(ask).toContainText('left as is: notes.md.');
  await expect(ask).toContainText('Another chat worked in this folder at the same time');
  await expect(ask.getByRole('button', { name: 'Cancel' })).toBeFocused();
  await page.screenshot({ path: testInfo.outputPath('ask-dark.png') });
  expect((await new AxeBuilder({ page }).include('.modal.confirm').withTags(['wcag2a', 'wcag2aa', 'wcag22aa']).analyze()).violations).toEqual([]);
  // Escape is a no: nothing went back, and the words are in the box again.
  await page.keyboard.press('Escape');
  await expect(ask).toHaveCount(0);
  await expect(boxOf(page)).toHaveValue('Now make it blue');
  expect(mock.asked.some((it) => it.type === 'go_back')).toBe(false);

  await boxOf(page).press('Enter');
  await ask.getByRole('button', { name: 'Go back and send' }).click();
  await expect.poll(() => mock.sent.length).toBe(1);
  expect(mock.asked.find((it) => it.type === 'go_back')?.files).toBe('seen');
  await chatOf(page).getByRole('button', { name: 'Undo the files' }).click();
  await expect(page.getByText('3 files put back as before. The chat did not change.')).toBeVisible();
});

test('without a picture the reason is said and the chat alone still goes back; a refusal keeps the words', async ({ page, openApp }) => {
  const why = 'This folder is not in a Git repository, so its files are not kept.';
  const mock = await openChat(page, openApp, { files: null, why, refuse: 'The agent is still at work. Stop it or wait until it has finished, then send again.' });
  await edit(page, 'Now make it blue');
  const bar = chatOf(page).getByRole('group', { name: 'Edit from here' });
  await expect(bar.getByRole('radio', { name: /^The chat and its files/ })).toBeDisabled();
  await expect(bar).toContainText(why);
  await boxOf(page).press('Enter');
  await expect(page.getByRole('alert').filter({ hasText: 'The agent is still at work' })).toBeVisible();
  await expect(boxOf(page)).toHaveValue('Now make it blue');
  await expect(chatOf(page).getByText('It is blue now.')).toBeVisible();
  expect(mock.sent).toEqual([]);
  mock.refuse = undefined;
  await boxOf(page).press('Enter');
  await expect.poll(() => mock.sent.length).toBe(1);
});

test('the switch in Settings asks before it removes what was kept', async ({ page, openApp }, testInfo) => {
  const saved: Record<string, boolean>[] = [];
  await page.route('**/api/v1/settings/features', async (route) => {
    if (route.request().method() === 'POST') saved.push(route.request().postDataJSON());
    await route.continue();
  });
  await useBuiltConsole(page);
  await openApp('#settings');
  const settings = page.getByRole('dialog');
  await settings.getByRole('navigation', { name: 'Settings sections' }).getByRole('button', { name: 'General', exact: true }).click();
  const keep = settings.getByRole('switch', { name: 'Keep the files of each turn' });
  await expect(keep).toBeChecked();
  await keep.scrollIntoViewIfNeeded();
  await page.screenshot({ path: testInfo.outputPath('switch.png') });
  await keep.click();
  const ask = page.getByRole('alertdialog', { name: 'Stop keeping the files of each turn?' });
  await ask.getByRole('button', { name: 'Cancel' }).click();
  await expect(keep).toBeChecked();
  expect(saved).toEqual([]);
  await keep.click();
  await ask.getByRole('button', { name: 'Turn off and remove' }).click();
  await expect(keep).not.toBeChecked();
  expect(saved.at(-1)?.turn_pictures_enabled).toBe(false);
  expect(saved.at(-1)?.agent_tools_enabled, 'the other switches stay').toBe(true);
  await keep.click();
  await expect.poll(() => saved.at(-1)?.turn_pictures_enabled).toBe(true);
  await expect(ask).toHaveCount(0);
});

test.describe('on a phone', () => {
  test.use({ hasTouch: true, isMobile: true, viewport: { width: 320, height: 640 } });
  test('the button shows under the tapped message, and nothing is wider than the screen', async ({ page, openApp }, testInfo) => {
    await openChat(page, openApp);
    // Its words wrap: the chat cuts off what is wider than itself.
    const line = (await chatOf(page).locator('.turn-files').nth(1).locator('span').first().boundingBox())!;
    expect(line.x + line.width).toBeLessThanOrEqual(320);
    const bubble = chatOf(page).locator('.bubble-wrap', { hasText: 'Now make it blue' });
    await bubble.locator('.bubble').tap();
    const button = bubble.getByRole('button', { name: 'Edit from here' });
    await expect(button).toBeVisible();
    expect((await button.boundingBox())!.height).toBeGreaterThanOrEqual(44);
    await button.tap();
    const bar = chatOf(page).getByRole('group', { name: 'Edit from here' });
    const files = bar.locator('label').nth(1);
    const [over, box] = [(await bar.boundingBox())!, (await chatOf(page).locator('.composer').boundingBox())!];
    expect(box.y - over.y - over.height, 'room between the bar and the message box').toBeGreaterThanOrEqual(6);
    expect((await files.boundingBox())!.height).toBeGreaterThanOrEqual(44);
    await files.tap();
    await page.screenshot({ path: testInfo.outputPath('phone-bar.png') });
    await boxOf(page).press('Control+Enter');
    if (!await page.getByRole('alertdialog').isVisible()) await chatOf(page).getByRole('button', { name: /^Send/ }).first().tap();
    await expect(page.getByRole('alertdialog')).toBeVisible();
    await page.screenshot({ path: testInfo.outputPath('phone-ask.png') });
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(320);
    const dialog = (await page.getByRole('alertdialog').boundingBox())!;
    expect(dialog.x).toBeGreaterThanOrEqual(0);
    expect(dialog.x + dialog.width).toBeLessThanOrEqual(320);
  });
});
