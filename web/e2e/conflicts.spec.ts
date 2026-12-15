import AxeBuilder from '@axe-core/playwright';
import { expect, test } from './fixtures';

const entry = {
  session_id: 'wt-a', branch: 'noyce/wt-a', base_branch: 'main', uncommitted: 'not_included',
  uncommitted_note: 'Uncommitted changes are not included: Noyce could not snapshot them, so only committed work was checked.',
  status: 'conflicts', conflict_files: 2,
  collisions: [
    { with: 'base', session_id: null, branch: 'main', files: [{ path: 'src/lib.rs', kind: 'content' }, { path: 'README.md', kind: 'add/add' }], hint: 'In the worktree, run `git rebase main` (or `git merge main`) and resolve the listed files. noyce/wt-a stays untouched until you do.' },
    { with: 'worktree', session_id: 'wt-b', branch: 'noyce/wt-b', files: [{ path: 'src/lib.rs', kind: 'content' }], hint: 'Merge one of noyce/wt-a and noyce/wt-b first, then run `git rebase <base>` on the other so its conflicts are resolved once, against the merged result.' },
  ],
  error: null,
};

for (const [name, size] of [['desktop', { width: 1280, height: 800 }], ['phone', { width: 390, height: 844 }]] as const) {
  test(`conflict prediction: badge, detail and tell the agent (${name})`, async ({ page, openApp }) => {
    await page.setViewportSize(size);
    let told: Record<string, unknown> | null = null;
    let chatId = '';
    await page.route('**/api/v1/command', async (route) => {
      const body = route.request().postDataJSON();
      if (body.type === 'conflicts') {
        const items = chatId ? [{ ...entry, session_id: chatId }] : [];
        return route.fulfill({ json: { type: 'conflicts', report: { generated_at: new Date().toISOString(), items } } });
      }
      if (body.type === 'conflict_notify') {
        told = body;
        return route.fulfill({ json: { type: 'conflict_notify_ack', status: 'queued', message: 'x' } });
      }
      if (body.type === 'session_changes') {
        return route.fulfill({ json: { type: 'session_changes', branch: 'noyce/wt-a', diff: '', files: [] } });
      }
      return route.continue();
    });
    await openApp();
    const openFirstChat = async () => {
      if (name === 'phone') await page.getByRole('button', { name: /^(Show sidebar|Pin sidebar open|Back to chats)$/ }).click();
      const row = page.locator('.chat-row').first();
      await expect(row).toBeVisible();
      return row;
    };
    // Learn the id of the first chat, then reload so the sidebar badge poll sees a conflict for it.
    await (await openFirstChat()).click();
    await expect.poll(() => page.url()).toContain('#/chat/');
    chatId = decodeURIComponent(page.url().split('#/chat/')[1]);
    await page.reload();
    await expect(page.locator('.app')).toBeVisible();
    const row = await openFirstChat();
    await expect(row.locator('.cf-badge')).toHaveText('2 conflicts');
    expect(await row.locator('.cf-badge').evaluate((el) => getComputedStyle(el).display)).not.toBe('none');
    await row.click();
    if (name === 'phone') await page.getByRole('button', { name: 'Show overview' }).click();
    const overview = page.getByRole('complementary', { name: 'Overview' });
    const toggle = overview.getByRole('button', { name: /Merge conflicts/ });
    await expect(toggle).toBeVisible();
    await expect(toggle.locator('.cf-badge')).toHaveText('2 conflicts');
    expect(await toggle.evaluate((el) => getComputedStyle(el).cursor)).toBe('pointer');
    await toggle.click();
    await expect(overview.getByText('src/lib.rs')).toBeVisible();
    await expect(overview.getByText('Both changed the same lines').first()).toBeVisible();
    await expect(overview.getByText('Both added this file')).toBeVisible();
    await expect(overview.getByRole('button', { name: 'noyce/wt-b' }).first()).toBeVisible();
    await expect(overview.getByText('Uncommitted changes are not included', { exact: false })).toBeVisible();
    await expect(overview.getByText('git rebase main', { exact: false })).toBeVisible();
    expect(await overview.getByRole('button', { name: 'Tell the agent' }).first().evaluate((el) => getComputedStyle(el).cursor)).toBe('pointer');
    await overview.getByRole('button', { name: 'Tell the agent' }).first().click();
    await expect(overview.getByText('Queued for the agent', { exact: false })).toBeVisible();
    expect(told).not.toBeNull();
    // No horizontal overflow at this width.
    expect(await overview.evaluate((el) => el.scrollWidth <= el.clientWidth + 1)).toBe(true);
    const axe = await new AxeBuilder({ page }).include('.overview').withTags(['wcag2a', 'wcag2aa', 'wcag22aa']).analyze();
    expect(axe.violations).toEqual([]);
  });
}

test('conflict prediction: an unavailable check explains what, why and recovery', async ({ page, openApp }) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  await page.route('**/api/v1/command', async (route) => {
    const body = route.request().postDataJSON();
    if (body.type === 'conflicts') return route.fulfill({ json: { type: 'error', message: 'Your desktop refused that.' } });
    if (body.type === 'session_changes') return route.fulfill({ json: { type: 'session_changes', files: [] } });
    return route.continue();
  });
  await openApp();
  await page.locator('.chat-row').first().click();
  const overview = page.getByRole('complementary', { name: 'Overview' });
  await overview.getByRole('button', { name: /Merge conflicts/ }).click();
  await expect(overview.getByText('Could not check for conflicts.')).toBeVisible();
  await expect(overview.getByText('press Check again', { exact: false })).toBeVisible();
});
