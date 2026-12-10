import { expect, test } from './fixtures';

test('Overview keeps the normal Sources section and omits dedicated Proof controls', async ({ page, openApp }) => {
  await openApp();
  await page.getByRole('navigation', { name: 'Projects and chats' }).locator('.chat-row').first().click();
  const overview = page.locator('[data-pane="overview"]');
  await expect(overview.getByRole('button', { name: /^Sources/ })).toBeVisible();
  await expect(overview.getByRole('region', { name: 'Proof attachments' })).toHaveCount(0);
  await expect(overview.getByRole('button', { name: 'Add proof' })).toHaveCount(0);
});
