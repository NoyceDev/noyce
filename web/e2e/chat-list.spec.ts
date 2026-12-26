// Pin, snooze and archive with Undo, against the real daemon, and the offer to remove worktrees.
import Axe from '@axe-core/playwright';
import { type Page } from '@playwright/test';
import { expect, test } from './fixtures';
import { startDaemon } from './daemon';

const sidebarOf = (page: Page) => page.getByRole('navigation', { name: 'Projects and chats' });
const undo = async (page: Page, text: string | RegExp) => {
  const said = page.locator('.chat-toast').filter({ hasText: text });
  await expect(said).toBeVisible();
  await said.getByRole('button', { name: 'Undo' }).click();
};

test('a chat is pinned, snoozed and archived, and each can be undone', async ({ page }) => {
  const own = await startDaemon();
  try {
    await page.goto(own.consoleUrl);
    const sidebar = sidebarOf(page);
    const rows = sidebar.locator('.chat-row-wrap');
    await expect(rows.first()).toBeVisible();
    const label = await rows.first().locator('summary').getAttribute('aria-label');
    const action = sidebar.getByLabel(label!, { exact: true });
    const choose = async (name: string) => { await action.click(); await page.getByRole('button', { name, exact: true }).click(); };

    await choose('Pin');
    const row = rows.filter({ has: page.getByLabel(label!, { exact: true }) });
    await expect(row.getByTitle('Pinned')).toBeVisible();
    await page.reload();
    await expect(row.getByTitle('Pinned')).toBeVisible();
    await choose('Unpin');
    await undo(page, 'Chat unpinned.');
    await expect(row.getByTitle('Pinned')).toBeVisible();

    // By keyboard alone: open the menu, snooze, choose the first time.
    await action.focus();
    await page.keyboard.press('Enter');
    await page.getByRole('button', { name: 'Snooze...', exact: true }).focus();
    await page.keyboard.press('Enter');
    await expect(page.getByRole('group', { name: 'Snooze until' }).getByRole('button').first()).toBeFocused();
    await page.keyboard.press('Enter');
    await expect(action).toBeHidden();
    await sidebar.getByRole('button', { name: '1 snoozed chat' }).click();
    await expect(action).toBeVisible();
    await choose('Bring back now');
    await expect(action).toBeHidden();
    await sidebar.getByRole('button', { name: 'Active chats', exact: true }).click();
    await expect(action).toBeVisible();

    await choose('Snooze...');
    await page.getByRole('button', { name: /^Tomorrow/ }).click();
    await undo(page, 'Chat snoozed until tomorrow 09:00.');
    await expect(action).toBeVisible();

    await choose('Archive');
    await undo(page, 'Chat archived.');
    await expect(action).toBeVisible();
  } finally {
    await page.unrouteAll({ behavior: 'ignoreErrors' });
    await own.stop();
  }
});

test('the snooze menu fits a small phone, with targets a finger can hit', async ({ page, openApp }) => {
  await page.setViewportSize({ width: 320, height: 640 });
  await openApp();
  if (!(await sidebarOf(page).isVisible())) await page.getByRole('button', { name: /sidebar|chats/i }).first().click();
  await sidebarOf(page).locator('.chat-row-wrap summary').first().click();
  await page.getByRole('button', { name: 'Snooze...', exact: true }).click();
  const menu = page.getByRole('group', { name: 'Snooze until' });
  await expect(menu).toBeVisible();
  for (const button of await menu.getByRole('button').all()) {
    const box = (await button.boundingBox())!;
    expect(box.x).toBeGreaterThanOrEqual(0);
    expect(box.x + box.width).toBeLessThanOrEqual(320);
    expect(box.height).toBeGreaterThanOrEqual(44);
  }
});

test('tidying is off until it is turned on in Settings, and stays on', async ({ page }) => {
  const own = await startDaemon();
  try {
    await page.goto(own.consoleUrl);
    const open = async () => {
      await sidebarOf(page).getByRole('button', { name: 'Settings', exact: true }).click();
      await page.getByRole('dialog').getByRole('button', { name: 'General', exact: true }).click();
    };
    await open();
    const archive = page.getByRole('switch', { name: 'Archive finished chats' });
    await expect(archive).toHaveAttribute('aria-checked', 'false');
    await expect(page.getByRole('switch', { name: 'Offer to remove merged worktrees' })).toHaveAttribute('aria-checked', 'false');
    const saved = page.waitForResponse((r) => r.url().endsWith('/settings/tidy') && r.request().method() === 'POST');
    await archive.click();
    expect(await (await saved).json()).toEqual({ archive_after_days: 7, offer_worktrees: false });
    await page.reload();
    await open();
    await expect(archive).toHaveAttribute('aria-checked', 'true');
  } finally {
    await page.unrouteAll({ behavior: 'ignoreErrors' });
    await own.stop();
  }
});

test('merged worktrees are only removed after the person looked at them', async ({ page, openApp }) => {
  const sent: unknown[] = [];
  const offers = ['one', 'two'].map((id) => ({ session_id: id, title: `Chat ${id}`, branch: `noyce/${id}`, base_branch: 'main', path: `/wt/${id}` }));
  let left = offers;
  await page.route('**/api/v1/tidy/worktrees', (route) => {
    if (route.request().method() === 'GET') return route.fulfill({ json: { worktrees: left } });
    const body = route.request().postDataJSON();
    sent.push(body);
    left = [];
    return route.fulfill({ json: { removed: (body.remove ?? []).map((id: string) => ({ session_id: id, branch: `noyce/${id}` })), failed: [] } });
  });
  await openApp();
  const bar = page.getByRole('region', { name: 'Worktrees to remove' });
  await expect(bar).toContainText('2 worktrees are merged, with nothing left to commit.');
  await bar.getByRole('button', { name: 'Review' }).click();
  const ask = page.getByRole('alertdialog', { name: 'Remove merged worktrees?' });
  await expect(ask.getByRole('button', { name: 'Cancel' })).toBeFocused();
  await ask.getByRole('checkbox').first().uncheck();
  expect(sent).toEqual([]);
  await ask.getByRole('button', { name: 'Remove 1 worktree' }).click();
  await expect(bar).toBeHidden();
  expect(sent).toEqual([{ remove: ['two'] }]);
  await expect(page.locator('.chat-toast')).toContainText('1 worktree removed.');
});

test('unfinished work is named in the confirmation, and never chosen beforehand', async ({ page, openApp }) => {
  await page.setViewportSize({ width: 1100, height: 800 });
  const sent: unknown[] = [];
  const row = (id: string, over: object) => ({ session_id: id, title: `Chat ${id}`, worker: false, branch: `noyce/${id}`, base_branch: 'main', path: `/wt/${id}`, asleep: false, exists: true, made: 3, commits: 0, files: 0, safe: true, seen: { session_id: id, commit: 'abcdef1234567890', changes: `print-${id}` }, ...over });
  let rows = [row('merged', {}), row('open', { commits: 3, files: 5, safe: false }), row('unknown', { commits: null, files: null, safe: false, seen: null })];
  await page.route('**/api/v1/tidy/worktrees/*/size', (route) => route.fulfill({ json: { bytes: 1_400_000 } }));
  await page.route('**/api/v1/tidy/worktrees/all', (route) => route.fulfill({ json: { worktrees: rows } }));
  await page.route('**/api/v1/tidy/worktrees', (route) => {
    if (route.request().method() === 'GET') return route.fulfill({ json: { worktrees: [] } });
    sent.push(route.request().postDataJSON());
    rows = rows.slice(2);
    return route.fulfill({ json: { removed: ['merged', 'open'].map((id) => ({ session_id: id, branch: `noyce/${id}`, commit: 'abcdef1234567890' })), failed: [] } });
  });
  await openApp();
  await sidebarOf(page).getByRole('button', { name: 'Settings', exact: true }).click();
  await page.getByRole('dialog').getByRole('button', { name: 'General', exact: true }).click();
  await page.getByRole('button', { name: 'Review', exact: true }).click();
  const list = page.getByRole('dialog', { name: 'Worktrees on this computer' });
  await expect(list).toContainText('3 commits that are not merged, 5 changed files not committed');
  await expect(list).toContainText('1.4 MB');
  const box = (name: string) => list.getByRole('checkbox', { name: new RegExp(`^Chat ${name}`) });
  await expect(box('unknown')).toBeDisabled();
  await expect(list.locator('input:checked')).toHaveCount(0);
  await list.getByRole('button', { name: 'Select those with nothing to lose' }).click();
  await expect(box('merged')).toBeChecked();
  await expect(box('open')).not.toBeChecked();
  await box('open').check();
  await list.getByRole('button', { name: 'Delete 2...' }).click();

  const ask = page.getByRole('alertdialog', { name: 'Delete 2 worktrees and their unfinished work?' });
  await expect(ask.getByRole('button', { name: 'Cancel' })).toBeFocused();
  await expect(ask.getByRole('list', { name: 'Lost for good' })).toHaveText('Chat open: 3 commits that are not merged and 5 changed or new files');
  await expect(ask).toContainText('cannot be brought back');
  const go = ask.getByRole('button', { name: 'Delete 2 worktrees and their unfinished work' });
  await expect(go).toHaveClass(/danger-solid/);
  // Escape closes the confirmation only.
  await page.keyboard.press('Escape');
  await expect(ask).toBeHidden();
  await expect(list).toBeVisible();
  expect(sent).toEqual([]);
  await list.getByRole('button', { name: 'Delete 2...' }).click();
  for (const scheme of ['light', 'dark'] as const) {
    await page.emulateMedia({ colorScheme: scheme });
    expect((await new Axe({ page }).include('.modal.confirm').analyze()).violations).toEqual([]);
  }
  await page.setViewportSize({ width: 320, height: 640 });
  const size = (await go.boundingBox())!;
  expect(size.x).toBeGreaterThanOrEqual(0);
  expect(size.x + size.width).toBeLessThanOrEqual(320);
  expect(size.height).toBeGreaterThanOrEqual(44);
  await go.click();
  await expect(list).toContainText('noyce/open deleted. Its last commit was abcdef123456.');
  expect(sent).toEqual([{ delete: ['merged', 'open'].map((id) => ({ session_id: id, commit: 'abcdef1234567890', changes: `print-${id}` })) }]);
});

test('the open chat is one shape with its menu, and rows do not touch', async ({ page, openApp }) => {
  await openApp('#/home');
  const rows = sidebarOf(page).locator('.chat-row-wrap');
  await rows.first().locator('.chat-row').click();
  await expect(rows.first().locator('.chat-row')).toHaveAttribute('aria-current', 'page');
  const look = await rows.first().evaluate((row) => {
    const style = getComputedStyle(row), menu = row.querySelector('summary')!.getBoundingClientRect(), box = row.getBoundingClientRect();
    return { filled: style.backgroundColor !== 'rgba(0, 0, 0, 0)', corners: new Set([style.borderTopLeftRadius, style.borderBottomLeftRadius, style.borderTopRightRadius]).size, menuInside: menu.left >= box.left && menu.right <= box.right + 0.5 };
  });
  expect(look).toEqual({ filled: true, corners: 1, menuInside: true });
  // This project has one chat: a copy of its row is the next one.
  const gap = await rows.first().evaluate((row) => { const next = row.cloneNode(true) as HTMLElement; row.after(next); return next.getBoundingClientRect().top - row.getBoundingClientRect().bottom; });
  expect(gap).toBeGreaterThanOrEqual(1);
});
