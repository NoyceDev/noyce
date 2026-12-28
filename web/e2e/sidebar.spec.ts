import path from 'node:path';
import { AxeBuilder, expect, test } from './fixtures';

test.beforeEach(async ({ page }) => {
  await page.route('**/app/app.js', (route) => route.fulfill({ path: path.resolve(__dirname, '../../crates/daemon/src/app-ui.js'), contentType: 'text/javascript' }));
  await page.route('**/app/app.css', (route) => route.fulfill({ path: path.resolve(__dirname, '../app-ui/app.css'), contentType: 'text/css' }));
  await page.route(/\/api\/v1\/sessions\?/, async (route) => {
    const response = await route.fetch();
    const body = await response.json();
    const seed = body.sessions[0];
    const now = new Date().toISOString();
    body.sessions = [
      { ...seed, title: 'Ycomb plan feasibility', project_name: 'noyce', state: 'thinking', status: 'working', last_event_at: now },
      { ...seed, id: 'sidebar-needs-you', title: 'Fix failing checks on Notii main', project_name: 'notii', project_id: 'notii', state: 'awaiting_approval', status: 'waiting', last_event_at: now, by_jake: true },
      ...Array.from({ length: 35 }, (_, i) => ({ ...seed, id: `sidebar-history-${i}`, title: `Earlier conversation ${i + 1}`, project_name: i < 25 ? 'noyce' : 'FYTT', project_id: i < 25 ? 'noyce-history' : 'fytt', state: 'idle', status: 'idle', last_event_at: '2026-11-01T10:00:00Z' })),
    ];
    return route.fulfill({ response, json: body });
  });
});

test('active chats stay above scrollable project history and computer controls fit', async ({ page, openApp }, info) => {
  await page.setViewportSize({ width: 1440, height: 1000 });
  await openApp();
  const sidebar = page.getByRole('navigation', { name: 'Projects and chats' });
  const active = sidebar.getByRole('region', { name: 'Active chats' });
  await expect(active.getByText('Ycomb plan feasibility')).toBeVisible();
  await expect(active.getByText('Fix failing checks on Notii main')).toBeVisible();
  await expect(sidebar.getByRole('combobox', { name: 'Chat computers' })).toBeVisible();
  await expect(sidebar.getByRole('combobox', { name: 'Chat computers' })).toBeEnabled();
  const before = await active.boundingBox();
  await sidebar.locator('.tree').evaluate((el) => { el.scrollTop = el.scrollHeight; });
  await expect(active.getByText('Ycomb plan feasibility')).toBeVisible();
  expect((await active.boundingBox())!.y).toBe(before!.y);
  const { violations } = await new AxeBuilder({ page }).include('.sidebar').withTags(['wcag2a', 'wcag2aa', 'wcag22aa']).analyze();
  expect(violations).toEqual([]);
  const overflow = await sidebar.evaluate((el) => el.scrollWidth > el.clientWidth + 1);
  expect(overflow).toBe(false);
  await sidebar.locator('.tree').evaluate((el) => { el.scrollTop = 0; });
  await sidebar.screenshot({ path: process.env.NOYCE_SIDEBAR_SHOT || info.outputPath('sidebar-desktop.png') });
});

test('the sidebar remains readable in a narrow window', async ({ page, openApp }, info) => {
  await page.setViewportSize({ width: 1000, height: 760 });
  await page.addInitScript(() => localStorage.setItem('noyce-app-sidebar', '220'));
  await openApp();
  const sidebar = page.getByRole('navigation', { name: 'Projects and chats' });
  await expect(sidebar).toHaveCSS('width', '220px');
  await expect(sidebar.getByRole('region', { name: 'Active chats' })).toBeVisible();
  await expect(sidebar.getByRole('combobox', { name: 'Chat computers' })).toBeVisible();
  expect(await sidebar.evaluate((el) => el.scrollWidth > el.clientWidth + 1)).toBe(false);
  await sidebar.screenshot({ path: process.env.NOYCE_SIDEBAR_NARROW_SHOT || info.outputPath('sidebar-narrow.png') });
});
