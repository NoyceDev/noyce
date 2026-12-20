import { expect, test } from './fixtures';

// Against the real daemon: desktop GET /api/v1/sessions must include remote_exposed so a shared
// chat shows its Remote badge, survives reload, offers "Remove from Remote", and toggles back.
test('sharing a chat with Remote shows the badge, persists across reload, and can be removed', async ({ page, openApp }) => {
  await openApp();
  const sidebar = page.getByRole('navigation', { name: 'Projects and chats' });
  const target = sidebar.locator('.chat-row-wrap').first();
  await expect(target).toBeVisible();
  const title = (await target.locator('.chat-row .title').textContent())?.trim() || '';
  expect(title.length).toBeGreaterThan(0);

  // Initially unshared.
  await expect(target.locator('.remote-chat-badge')).toHaveCount(0);

  // Share with Remote.
  await target.hover();
  await target.getByLabel(`Actions for ${title}`, { exact: true }).click();
  await target.getByRole('button', { name: 'Share with Remote', exact: true }).click();
  await expect(target.locator('.remote-chat-badge')).toBeVisible();
  await expect(target.locator('.remote-chat-badge')).toHaveAttribute('title', 'Shared with Remote');

  // Reload to verify the real daemon returns remote_exposed: true in GET /api/v1/sessions.
  await page.reload();
  const reloadedTarget = sidebar.locator('.chat-row-wrap').filter({ hasText: title }).first();
  await expect(reloadedTarget).toBeVisible();
  await expect(reloadedTarget.locator('.remote-chat-badge')).toBeVisible();

  // Remove from Remote.
  await reloadedTarget.hover();
  await reloadedTarget.getByLabel(`Actions for ${title}`, { exact: true }).click();
  await reloadedTarget.getByRole('button', { name: 'Remove from Remote', exact: true }).click();
  await expect(reloadedTarget.locator('.remote-chat-badge')).toHaveCount(0);

  // Menu toggles back to Share with Remote.
  await reloadedTarget.hover();
  await reloadedTarget.getByLabel(`Actions for ${title}`, { exact: true }).click();
  await expect(reloadedTarget.getByRole('button', { name: 'Share with Remote', exact: true })).toBeVisible();
});
