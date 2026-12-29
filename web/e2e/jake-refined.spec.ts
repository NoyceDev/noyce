// Work Jake put more clearly (#959): his wording is there to read, and nothing starts before the
// person picks it or their own. The database holds the tasks, so no agent runs here.
import path from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { type Daemon, startDaemon } from './daemon';
import { AxeBuilder, expect, setTheme, test } from './fixtures';

const MINE = 'export crashes when nothing in it, fix pls';
const HIS = 'Exporting an empty cart crashes. Make it write a file with only the header row, and add a test for it.';

let daemon: Daemon;
test.beforeAll(async () => {
  daemon = await startDaemon({ noAgents: true });
  const command = (body: object) => fetch(`${daemon.base}/api/v1/command`, { method: 'POST', headers: { Authorization: `Bearer ${daemon.token}`, 'Content-Type': 'application/json' }, body: JSON.stringify(body) });
  await command({ type: 'jake', op: 'meet', on: false });
  const db = new DatabaseSync(path.join(daemon.home, 'state.db'));
  db.exec('PRAGMA busy_timeout = 10000');
  const now = new Date().toISOString();
  db.prepare("INSERT INTO project(id, canonical_key, repo_root, name) VALUES ('demo', 'demo', '/work/shop', 'shop')").run();
  const add = (n: number, title: string, about: string, wanted: object) => {
    db.prepare("INSERT INTO jake_task(id, source, external_id, project_id, ticket_key, title, body_redacted, template, status, wanted_json, created_at, updated_at) VALUES (?, 'local', ?, 'demo', '', ?, '', 'implement_only', 'proposed', ?, ?, ?)").run(`t${n}`, `t${n}`, title, JSON.stringify(wanted), now, now);
    db.prepare("INSERT INTO jake_event(id, source, kind, external_id, title, labels_json, payload_redacted, updated_at, seen_at) VALUES (?, 'local', 'approval_waiting', ?, ?, '[]', '', ?, ?)").run(n, `t${n}`, title, now, now);
    db.prepare('INSERT INTO jake_brief_item(id, event_id, kind, task_id, created_at) VALUES (?, ?, ?, ?, ?)').run(n, n, about, `t${n}`, now);
  };
  add(1, 'Faster search', 'task_proposed', { said: 'make search faster' });
  add(2, 'Export', 'refined', { said: MINE, refined: HIS, refined_at: now });
  db.close();
  // The button is there only for who turned it on.
  await command({ type: 'jake', op: 'settings', settings: { refines: true } });
});
test.afterAll(async () => { await daemon.stop(); });

for (const [width, theme] of [[1280, 'light'], [390, 'dark']] as const) {
  test(`his wording is one of his bubbles, and either can be chosen at ${width}px`, async ({ page }, info) => {
    await page.setViewportSize({ width, height: 844 });
    await page.goto(`${daemon.consoleUrl}#jake`);
    await setTheme(page, theme);
    // Their own words are in their own message, so he does not say them again.
    await expect(page.getByText(MINE)).toHaveCount(0);
    await expect(page.getByText(HIS)).toBeVisible();
    // His wording is a bubble like his others, and what comes after buttons starts a new group.
    const look = (text: string) => page.locator('.jake-bubble').filter({ hasText: text }).evaluate((it) => { const css = getComputedStyle(it); return [css.backgroundColor, css.fontSize, css.borderTopLeftRadius, css.borderBottomLeftRadius, css.borderTopRightRadius]; });
    const [ground, size] = await look('Hey, I');
    expect(await look(HIS)).toEqual([ground, size, '6px', '6px', '18px']);
    expect(await look('Faster search')).toEqual([ground, size, '18px', '6px', '18px']);
    // The offer that was not refined says what refining costs.
    await expect(page.getByRole('button', { name: /Refine first.*Uses extra tokens/ })).toHaveCount(1);
    await expect(page.getByRole('button', { name: /Refine first/ }).locator('svg path').first()).toBeAttached();
    await expect(page.getByRole('button', { name: /Use my words|Start with my own words/ })).toHaveCount(1);
    expect(await page.evaluate(() => document.documentElement.scrollWidth - innerWidth)).toBeLessThanOrEqual(0);
    const bad = await new AxeBuilder({ page }).disableRules(['region', 'page-has-heading-one']).analyze();
    expect(bad.violations.map((it) => it.id)).toEqual([]);
    await page.screenshot({ path: info.outputPath(`refined-${width}.png`) });
  });
}

test('the offer to refine is a setting', async ({ page }, info) => {
  await page.setViewportSize({ width: 1280, height: 844 });
  await page.goto(`${daemon.consoleUrl}#jake`);
  await page.locator('.jake-who').click();
  await page.getByRole('button', { name: /Jake.s settings/ }).click();
  const offer = page.getByRole('switch', { name: 'Offer to refine new work' });
  await expect(offer).toBeChecked();
  await offer.scrollIntoViewIfNeeded();
  await page.screenshot({ path: info.outputPath('refine-setting.png') });
  await offer.click();
  await expect(offer).not.toBeChecked();
  await page.goto(`${daemon.consoleUrl}#jake`);
  await expect(page.getByText(HIS)).toBeVisible();
  await expect(page.getByRole('button', { name: /Refine first/ })).toHaveCount(0);
});
