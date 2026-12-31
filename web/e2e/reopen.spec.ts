import path from 'node:path';
import { AxeBuilder, expect, test } from './fixtures';

// The console of this checkout, whatever the test binary was built with.
test.beforeEach(async ({ page }) => {
  await page.route('**/app/app.js', (route) => route.fulfill({ path: path.resolve(__dirname, '../../crates/daemon/src/app-ui.js'), contentType: 'text/javascript' }));
  await page.route('**/app/app.css', (route) => route.fulfill({ path: path.resolve(__dirname, '../app-ui/app.css'), contentType: 'text/css' }));
});

// After a restart one quiet line says which chats were running. Nothing opens by itself.

type Row = { session_id: string; title: string; agent: string; worker?: boolean; reason?: string | null };
const before = (): Row[] => [
  { session_id: 'one', title: 'Fix the login', agent: 'claude-code' },
  { session_id: 'two', title: 'Write the docs', agent: 'codex', worker: true },
  { session_id: 'three', title: 'Try the script', agent: 'generic-cli:aider' },
];

for (const phone of [false, true]) {
  test(`${phone ? 'phone' : 'desktop'}: chats that ran are offered, chosen, reopened or dismissed`, async ({ page, openApp }, testInfo) => {
    if (phone) await page.setViewportSize({ width: 390, height: 844 });
    let rows = before();
    const seen: Record<string, unknown>[] = [];
    await page.route('**/api/v1/command', async (route) => {
      const req = route.request().postDataJSON() as Record<string, unknown> | null;
      const type = String(req?.type ?? '');
      if (!type.startsWith('reopen_')) { await route.fallback(); return; }
      if (type !== 'reopen_list') seen.push(req as Record<string, unknown>);
      const ids = (req?.sessions as string[]) ?? [];
      if (type === 'reopen_dismiss') rows = rows.filter((r) => !ids.includes(r.session_id));
      if (type === 'reopen_chats') {
        rows = rows.filter((r) => !ids.includes(r.session_id) || r.session_id === 'three')
          .map((r) => (ids.includes(r.session_id) ? { ...r, reason: 'Noyce does not keep the command of a terminal agent. Start it again in its folder.' } : r));
      }
      await route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify(type === 'reopen_list' ? { type, chats: rows } : { type, sessions: ids, done: true }) });
    });
    await openApp();
    const bar = page.getByRole('region', { name: 'Chats that were running' });
    await expect(bar).toContainText('3 chats were running when Noyce closed.');
    expect(seen).toEqual([]);
    await expect(page.getByRole('dialog', { name: /running/ })).toHaveCount(0);
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth + 1)).toBe(true);
    if (phone) expect(Math.round((await bar.getByRole('button', { name: 'Reopen all' }).boundingBox())!.height)).toBeGreaterThanOrEqual(44);

    await bar.getByRole('button', { name: 'Choose' }).click();
    await bar.getByRole('checkbox', { name: /Fix the login/ }).uncheck();
    const axe = await new AxeBuilder({ page }).include('.reopen-bar').analyze();
    expect(axe.violations).toEqual([]);
    await page.screenshot({ path: testInfo.outputPath('reopen.png') });
    await bar.getByRole('button', { name: 'Reopen 2' }).click();
    await expect.poll(() => seen).toHaveLength(1);
    // Workers wait for a message unless the person says otherwise.
    expect(seen[0]).toMatchObject({ type: 'reopen_chats', sessions: ['two', 'three'], workers_go_on: false });
    await expect(bar).toContainText('Try the script');
    await expect(bar).toContainText('Noyce does not keep the command of a terminal agent.');
    await expect(bar).not.toContainText('Write the docs');

    await bar.getByRole('button', { name: 'Dismiss' }).click();
    await expect(bar).toHaveCount(0);
    expect(seen[1]).toMatchObject({ type: 'reopen_dismiss', sessions: ['one', 'three'] });
  });
}

test('workers go on only when the person says so', async ({ page, openApp }) => {
  let asked: Record<string, unknown> | null = null;
  await page.route('**/api/v1/command', async (route) => {
    const req = route.request().postDataJSON() as Record<string, unknown> | null;
    const type = String(req?.type ?? '');
    if (!type.startsWith('reopen_')) { await route.fallback(); return; }
    if (type === 'reopen_chats') asked = req;
    await route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify({ type, chats: asked ? [] : before() }) });
  });
  await openApp();
  const bar = page.getByRole('region', { name: 'Chats that were running' });
  await bar.getByRole('checkbox', { name: 'Let workers go on' }).check();
  await bar.getByRole('button', { name: 'Reopen all' }).click();
  await expect.poll(() => asked).toMatchObject({ sessions: ['one', 'two', 'three'], workers_go_on: true });
  await expect(bar).toHaveCount(0);
});

test('chats that were reopened are offered again after another restart', async ({ page, openApp }) => {
  let rows = before();
  await page.route('**/api/v1/command', async (route) => {
    const type = String((route.request().postDataJSON() as Record<string, unknown> | null)?.type ?? '');
    if (!type.startsWith('reopen_')) { await route.fallback(); return; }
    if (type === 'reopen_chats') rows = [];
    await route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify({ type, chats: rows }) });
  });
  await openApp();
  const bar = page.getByRole('region', { name: 'Chats that were running' });
  await bar.getByRole('button', { name: 'Reopen all' }).click();
  await expect(bar).toHaveCount(0);
  // The window stayed open while Noyce was updated, and the same chats ran.
  rows = before();
  await page.evaluate(() => window.dispatchEvent(new Event('focus')));
  await expect(bar).toContainText('3 chats were running when Noyce closed.');
  await expect(bar.getByRole('button', { name: 'Reopen all' })).toBeVisible();
});
