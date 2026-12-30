// Every chat and project action updates every place that shows it at once, with no reload, on
// the demo data path (web/app-ui/data/demo.ts keeps these changes for the visit). The demo keeps
// navigation in memory, so screens are opened by clicking, as a visitor would.
// Run against a server already up: NOYCE_WEB_BASE_URL=http://localhost:3311 npx playwright test -c playwright.web.config.ts live-refresh-demo
import { expect, test, type Page } from '@playwright/test';

async function openDemo(page: Page, chatTitle?: string) {
  await page.goto('/demo');
  await expect(page.locator('.app')).toBeVisible({ timeout: 60_000 });
  await expect(page.getByRole('navigation', { name: 'Projects and chats' }).getByRole('button', { name: /Fix flaky cart test/ })).toBeVisible({ timeout: 30_000 });
  if (chatTitle) {
    await row(page, chatTitle).click();
    await expect(page.locator('.crumb')).toContainText(chatTitle);
  }
}

const sidebar = (page: Page) => page.getByRole('navigation', { name: 'Projects and chats' });
const row = (page: Page, title: string) => sidebar(page).getByRole('button', { name: new RegExp(title) });

async function chatAction(page: Page, title: string, action: string) {
  await sidebar(page).getByLabel(`Actions for ${title}`).click();
  await sidebar(page).getByRole('group', { name: 'Chat actions' }).getByRole('button', { name: action, exact: true }).click();
}

test('deleting the open chat from the sidebar closes it and removes it everywhere at once', async ({ page }) => {
  await openDemo(page, 'Fix flaky cart test');
  await chatAction(page, 'Fix flaky cart test', 'Delete');
  const dialog = page.getByRole('alertdialog');
  await expect(dialog).toContainText('Delete Fix flaky cart test?');
  await dialog.getByRole('button', { name: 'Delete chat' }).dblclick();
  // The open chat closes, the sidebar row goes, and nothing waits for a timer.
  await expect(page.locator('.crumb')).toHaveCount(0, { timeout: 3_000 });
  await expect(row(page, 'Fix flaky cart test')).toHaveCount(0, { timeout: 3_000 });
  // Quick open (search) no longer offers it.
  await page.keyboard.press('Control+k');
  await page.keyboard.type('flaky');
  await expect(page.getByRole('dialog').getByText('Fix flaky cart test')).toHaveCount(0);
  await page.keyboard.press('Escape');
});

test('deleting every chat in a project removes them all from the sidebar and Home', async ({ page }) => {
  await openDemo(page);
  const folder = sidebar(page).locator('.folder-row', { hasText: 'storefront' });
  await folder.getByRole('button', { name: 'More for storefront' }).click();
  await sidebar(page).getByRole('menuitem', { name: 'Delete chats...' }).click();
  const dialog = page.getByRole('alertdialog');
  await expect(dialog).toContainText('Delete 2 chats in storefront?');
  await expect(dialog).toContainText('any agent still running is stopped first');
  await dialog.getByRole('button', { name: 'Delete chats' }).click();
  await expect(row(page, 'Build the checkout flow')).toHaveCount(0, { timeout: 3_000 });
  await expect(row(page, 'Fix flaky cart test')).toHaveCount(0);
  await expect(page.getByRole('status').filter({ hasText: '2 chats deleted' })).toBeVisible();
  await expect(page.getByText(/Continue "(Build the checkout flow|Fix flaky cart test)"/)).toHaveCount(0);
  await expect(row(page, 'Clean up deploy pipeline')).toBeVisible();
});

test('archive, restore and rename update the sidebar and the title bar at once', async ({ page }) => {
  await openDemo(page);
  // docs-site is the fourth project, so its folder starts closed.
  await sidebar(page).getByRole('button', { name: 'docs-site', exact: true }).click();
  await row(page, 'Write the API changelog').click();
  await expect(page.locator('.crumb')).toContainText('Write the API changelog');
  await chatAction(page, 'Write the API changelog', 'Rename');
  const title = sidebar(page).getByLabel('Chat title');
  await title.fill('API changelog for 2.0');
  await sidebar(page).getByRole('button', { name: 'Save title' }).click();
  await expect(row(page, 'API changelog for 2.0')).toBeVisible({ timeout: 3_000 });
  await expect(page.locator('.crumb')).toContainText('API changelog for 2.0');

  await chatAction(page, 'API changelog for 2.0', 'Archive');
  await expect(row(page, 'API changelog for 2.0')).toHaveCount(0, { timeout: 3_000 });
  await expect(page.locator('.crumb')).toHaveCount(0);
  await sidebar(page).getByRole('button', { name: 'Archived', exact: true }).click();
  await expect(row(page, 'API changelog for 2.0')).toBeVisible();
  await chatAction(page, 'API changelog for 2.0', 'Restore');
  await expect(row(page, 'API changelog for 2.0')).toHaveCount(0, { timeout: 3_000 });
  await sidebar(page).getByRole('button', { name: 'Active chats' }).click();
  await expect(row(page, 'API changelog for 2.0')).toBeVisible();
});

test('archiving a project hides it from the sidebar at once', async ({ page }) => {
  await openDemo(page);
  const folder = sidebar(page).locator('.folder-row', { hasText: 'infra' });
  await folder.getByRole('button', { name: 'More for infra' }).click();
  await sidebar(page).getByRole('menuitem', { name: 'Archive project' }).click();
  await expect(page.getByRole('status').filter({ hasText: 'infra archived' })).toBeVisible();
  await expect(sidebar(page).locator('.folder-row', { hasText: 'infra' })).toHaveCount(0, { timeout: 3_000 });
  await expect(sidebar(page).getByRole('button', { name: /1 archived folder hidden/ })).toBeVisible();
});

test('deleting a scheduled task removes it from the list at once', async ({ page }) => {
  await openDemo(page);
  await sidebar(page).getByRole('button', { name: 'Automations' }).click();
  const panel = page.getByRole('tabpanel');
  const rows = panel.getByRole('list', { name: 'Scheduled tasks' }).locator('li');
  const item = rows.filter({ hasText: 'Dependency check' });
  await expect(item).toBeVisible({ timeout: 15_000 });
  await item.click();
  const details = panel.getByRole('complementary', { name: 'Task details' });
  await details.getByRole('button', { name: 'Delete task' }).click();
  await expect(details.getByText('Delete this task?')).toBeVisible();
  await details.getByRole('button', { name: 'Delete', exact: true }).click();
  await expect(rows.filter({ hasText: 'Dependency check' })).toHaveCount(0, { timeout: 3_000 });
});

test('Jake has a conversation to look at, and his draft can be sent', async ({ page }) => {
  await openDemo(page);
  await page.getByRole('button', { name: /^Jake/ }).first().click();
  const thread = page.getByRole('log', { name: 'Messages' });
  await expect(thread).toContainText('Flaky cart test is ready.');
  await expect(page.getByRole('button', { name: 'Try again' })).toHaveCount(0);
  await thread.getByRole('button', { name: 'Send it' }).click();
  await expect(thread.getByRole('button', { name: 'Send it' })).toHaveCount(0);
  await page.getByRole('textbox', { name: /Message/ }).fill('fix the login bug');
  await page.keyboard.press('Enter');
  await expect(thread).toContainText('this is a demo');
});
