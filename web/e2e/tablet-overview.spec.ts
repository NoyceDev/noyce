import path from 'node:path';
import { test, expect } from './fixtures';

test.beforeEach(async ({ page }) => {
  await page.route('**/app/app.js', (r) => r.fulfill({ path: path.resolve(__dirname, '../../crates/daemon/src/app-ui.js'), contentType: 'text/javascript' }));
  await page.route('**/app/app.css', (r) => r.fulfill({ path: path.resolve(__dirname, '../app-ui/app.css'), contentType: 'text/css' }));
});

// R13: on a tablet the Overview floats over the chat from the right edge. The split layout
// placed it by its left edge too, so it started at 70% and ran off the screen.
for (const width of [768, 900, 1100]) {
  test(`the Overview stays on screen at ${width} px`, async ({ page, openApp }) => {
    await page.setViewportSize({ width, height: 900 });
    await openApp('#/');
    await page.locator('.chat-row').first().click();
    const overview = page.locator('.chat-workspace > .overview');
    // It floats over the chat here, so a chat opens with it closed and the composer clear.
    await expect(overview).toBeHidden();
    await page.getByRole('button', { name: /^Show overview$/i }).click();
    await expect(overview).toBeVisible();
    // Panes animate into place (180 ms); measure once they settle.
    const overflow = async () => {
      const box = await overview.boundingBox();
      const workspace = await page.locator('.chat-workspace').boundingBox();
      if (!box || !workspace) return Number.POSITIVE_INFINITY;
      return Math.max(workspace.x - box.x, box.x + box.width - (workspace.x + workspace.width));
    };
    await expect.poll(overflow, { timeout: 3000 }).toBeLessThanOrEqual(1);
    // No split handle sits over it: its buttons take the click.
    await expect(page.getByRole('separator', { name: 'Resize Chat and Overview' })).toBeHidden();
    await overview.getByRole('button', { name: /Agent terminal/ }).click({ trial: true });
    // Touching the chat behind it closes it, like a drawer.
    const workspace = await page.locator('.chat-workspace').boundingBox();
    await page.mouse.click(workspace!.x + 40, workspace!.y + workspace!.height / 2);
    await expect(overview).toBeHidden();
  });
}
