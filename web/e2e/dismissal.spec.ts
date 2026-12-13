import path from 'node:path';
import { test, expect } from './fixtures';

test.beforeEach(async ({ page }) => {
  await page.route('**/app/app.js', (route) => route.fulfill({ path: path.resolve(__dirname, '../../crates/daemon/src/app-ui.js'), contentType: 'text/javascript' }));
  await page.route('**/app/app.css', (route) => route.fulfill({ path: path.resolve(__dirname, '../app-ui/app.css'), contentType: 'text/css' }));
  await page.route(/\/api\/v1\/sessions\?/, async (route) => {
    const response = await route.fetch();
    const body = await response.json();
    for (const session of body.sessions || []) session.managed = true;
    await route.fulfill({ response, json: body });
  });
  await page.route('**/api/v1/command', (route) => route.request().postDataJSON().type === 'worktree_ports'
    ? route.fulfill({ json: { type: 'worktree_ports', range: { base: 20000, end: 20019 }, previews: [], busy: [] } }) : route.continue());
});

for (const width of [1440, 390]) {
  test(`outside clicks dismiss action menus and preview dialog at ${width}px`, async ({ page, openApp }) => {
    await page.setViewportSize({ width, height: 900 });
    await openApp();
    if (width === 390) await page.getByRole('button', { name: 'Chats', exact: true }).click();
    await page.locator('.chat-row').first().click();
    const selectors = ['.titlebar .chat-actions'];
    if (width === 1440) selectors.push('.titlebar .move-workspace-pane', '.add-pane', 'approvals');
    for (const selector of selectors) {
      if (selector === '.add-pane') {
        // The Add pane menu is a button with a popup, not a details element.
        const trigger = page.getByRole('button', { name: 'Add pane', exact: true });
        await trigger.click();
        await expect(trigger).toHaveAttribute('aria-expanded', 'true');
        await expect(page.getByRole('group', { name: 'Add pane' })).toBeVisible();
        await page.mouse.click(2, 2);
        await expect(trigger).toHaveAttribute('aria-expanded', 'false');
        await expect(page.getByRole('group', { name: 'Add pane' })).toHaveCount(0);
        continue;
      }
      if (selector === 'approvals') {
        // Approval settings moved into the composer (#623): a button with a popup menu.
        const trigger = page.getByRole('button', { name: 'Approval settings', exact: true });
        await trigger.click();
        await expect(trigger).toHaveAttribute('aria-expanded', 'true');
        await expect(page.getByRole('menu', { name: 'Approval settings' })).toBeVisible();
        await page.mouse.click(2, 2);
        await expect(trigger).toHaveAttribute('aria-expanded', 'false');
        await expect(page.getByRole('menu', { name: 'Approval settings' })).toHaveCount(0);
        continue;
      }
      const menu = page.locator(selector).first();
      await menu.locator(':scope > summary').click();
      await expect(menu).toHaveAttribute('open', '');
      await page.mouse.click(2, 2);
      await expect(menu).not.toHaveAttribute('open', '');
    }
    const actions = page.locator('.titlebar .chat-actions').first();
    await actions.locator(':scope > summary').click();
    await actions.getByRole('button', { name: 'Delete', exact: true }).click();
    const confirm = page.getByRole('alertdialog');
    await expect(confirm).toBeVisible();
    await page.mouse.click(2, 2);
    await expect(confirm).toHaveCount(0);
    await page.mouse.click(2, 2);
    await expect(actions).not.toHaveAttribute('open', '');
    if (width === 1440) {
      await page.getByRole('navigation', { name: 'Projects and chats' }).getByRole('button', { name: 'Settings', exact: true }).click();
      await expect(page.locator('.modal.settings')).toBeVisible();
      // Settings is a full page now, so there is no outside to click; Close and Escape dismiss it.
      await page.getByRole('button', { name: 'Close settings' }).click();
      await expect(page.locator('.modal.settings')).toHaveCount(0);
      await page.keyboard.press('Control+k');
      await expect(page.locator('.search-backdrop')).toBeVisible();
      await page.mouse.click(2, 2);
      await expect(page.locator('.search-backdrop')).toHaveCount(0);
    }
    await page.getByRole('button', { name: 'Preview ports', exact: true }).click();
    const dialog = page.getByRole('dialog', { name: 'Preview ports', exact: true });
    await expect(dialog).toBeVisible();
    await dialog.getByRole('heading', { name: 'Preview ports' }).click();
    await expect(dialog).toBeVisible();
    await page.mouse.click(2, 2);
    await expect(dialog).toHaveCount(0);
  });
}
