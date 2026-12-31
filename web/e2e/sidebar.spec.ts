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

test('an active chat takes one line, and all of the computer choice is one control', async ({ page, openApp }) => {
  await page.setViewportSize({ width: 1440, height: 1000 });
  await openApp();
  const active = page.getByRole('region', { name: 'Active chats' });
  const waits = active.locator('.chat-row-wrap').filter({ hasText: 'Fix failing checks on Notii main' });
  await expect(waits.getByText('Needs you', { exact: true })).toBeVisible();
  await expect(active.locator('.chat-row-wrap').filter({ hasText: 'Ycomb plan feasibility' }).getByText('noyce', { exact: true })).toBeVisible();
  for (const row of await active.locator('.chat-row-wrap').all()) {
    expect((await row.boundingBox())!.height).toBeLessThanOrEqual(34);
    const [title, note] = [(await row.locator('.title').boundingBox())!, (await row.locator('.hit').boundingBox())!];
    expect(Math.abs(title.y + title.height / 2 - note.y - note.height / 2), 'the note is beside the title').toBeLessThan(2);
    expect(title.width, 'the title keeps most of the line').toBeGreaterThan(note.width);
  }
  // The picture is in the control: hovering colors it all, and a click on the picture opens it.
  const scope = page.locator('.chat-scope');
  const select = scope.getByRole('combobox', { name: 'Chat computers' });
  expect(await select.boundingBox()).toEqual(await scope.boundingBox());
  const icon = (await scope.locator(':scope > svg').boundingBox())!;
  await page.mouse.click(icon.x + icon.width / 2, icon.y + icon.height / 2);
  await expect(page.getByRole('option', { name: 'All computers' })).toBeVisible();
});

for (const height of [1000, 560]) test(`opening and closing the sidebar moves no icon, and the page beside it glides (${height}px high)`, async ({ page, openApp }) => {
  await page.setViewportSize({ width: 1440, height });
  await openApp();
  const shell = page.locator('#app-sidebar-shell');
  // Every frame from the click until the motion is over.
  const watch = (button: string) => page.evaluate(async (name) => {
    const side = document.querySelector<HTMLElement>('#app-sidebar-shell')!;
    const beside = [...side.parentElement!.children].find((el) => el !== side && !el.classList.contains('resizer'))!;
    const read = () => ({
      width: side.getBoundingClientRect().width,
      beside: beside.getBoundingClientRect().left,
      icons: [...side.querySelectorAll('.nav-row > :first-child')].map((el) => { const r = el.getBoundingClientRect(); return [r.left, r.top]; }),
      list: side.querySelector('.active-chats') !== null,
    });
    const frames = [read()];
    document.querySelector<HTMLElement>(`[aria-label="${name}"]`)!.click();
    const end = performance.now() + 600;
    while (performance.now() < end) { await new Promise(requestAnimationFrame); frames.push(read()); }
    return frames;
  }, button);
  await expect(page.getByRole('region', { name: 'Active chats' })).toBeVisible();
  for (const button of ['Unpin sidebar', 'Pin sidebar open']) {
    const frames = await watch(button);
    const [first] = frames;
    expect(first.icons).toHaveLength(9);
    expect(new Set(frames.map((f) => Math.round(f.width))).size, 'it is animated').toBeGreaterThan(3);
    const moved = Math.max(...frames.flatMap((f) => f.icons.flatMap(([x, y], i) => [Math.abs(x - first.icons[i][0]), Math.abs(y - first.icons[i][1])])));
    expect(moved, `${button}: farthest an icon moved`).toBeLessThan(0.5);
    // The gap beside it grows with the sidebar, never at once.
    const open = Math.max(...frames.map((f) => f.width));
    const jump = Math.max(...frames.map((f) => Math.abs(f.beside - f.width - (12 * (f.width - 56)) / (open - 56))));
    expect(jump, `${button}: the page beside it is off its path by`).toBeLessThan(1);
    expect(frames.every((f) => f.list), 'the chats fade as they are').toBe(true);
  }
  await expect(shell).toHaveAttribute('data-collapsed', 'false');
});

test('the sidebar remains readable in a narrow window', async ({ page, openApp }, info) => {
  await page.setViewportSize({ width: 1000, height: 760 });
  await page.addInitScript(() => localStorage.setItem('noyce-app-sidebar', '220'));
  await openApp();
  const sidebar = page.getByRole('navigation', { name: 'Projects and chats' });
  await expect(sidebar).toHaveCSS('width', '220px');
  await expect(sidebar.getByRole('region', { name: 'Active chats' })).toBeVisible();
  // The title keeps the line: the dot still says who waits.
  await expect(sidebar.locator('.active-list .hit').first()).toBeHidden();
  await expect(sidebar.locator('.active-list').getByLabel('Needs you')).toBeVisible();
  await expect(sidebar.getByRole('combobox', { name: 'Chat computers' })).toBeVisible();
  expect(await sidebar.evaluate((el) => el.scrollWidth > el.clientWidth + 1)).toBe(false);
  await sidebar.screenshot({ path: process.env.NOYCE_SIDEBAR_NARROW_SHOT || info.outputPath('sidebar-narrow.png') });
});

test('a chat stays in Active chats for as long as it has its dot', async ({ page, openApp }) => {
  await page.setViewportSize({ width: 1440, height: 1000 });
  const ago = (minutes: number) => new Date(Date.now() - minutes * 60_000).toISOString();
  const rows = [
    { id: 'dot-works', title: 'Works now', state: 'thinking', status: 'working', last_event_at: ago(0) },
    { id: 'dot-done', title: 'Finished a moment ago', state: 'idle', status: 'idle', last_event_at: ago(2), agent: 'codex' },
    { id: 'dot-old', title: 'Finished before', state: 'idle', status: 'idle', last_event_at: ago(16) },
  ];
  await page.route(/\/api\/v1\/sessions\?/, async (route) => {
    const response = await route.fetch();
    const body = await response.json();
    body.sessions = rows.map((row) => ({ ...body.sessions[0], project_name: 'noyce', project_id: 'noyce', ...row }));
    return route.fulfill({ response, json: body });
  });
  await page.clock.install();
  await openApp();
  const sidebar = page.getByRole('navigation', { name: 'Projects and chats' });
  const active = sidebar.getByRole('region', { name: 'Active chats' });
  const tree = sidebar.locator('.tree');
  await expect(active.locator('.title')).toHaveText(['Works now', 'Finished a moment ago']);
  await expect(active.locator('small')).toHaveText('2');
  await expect(tree.getByText('Finished before')).toBeVisible();
  await expect(tree.locator('.dot:not(.none)')).toHaveCount(0);
  // Its dot goes out with no news from Noyce, and it goes back to its project with that.
  await page.clock.fastForward('14:00');
  await expect(active.locator('.title')).toHaveText(['Works now']);
  await expect(tree.getByText('Finished a moment ago')).toBeVisible();
  await expect(tree.locator('.dot:not(.none)')).toHaveCount(0);
});
