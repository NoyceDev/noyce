// One text, several agents: the message with a row for each step, as the phone and the computer
// show it. The database holds the task, so no agent starts here.
import path from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import AxeBuilder from '@axe-core/playwright';
import type { Page } from '@playwright/test';
import { type Daemon, startDaemon } from './daemon';
import { expect, setTheme, test } from './fixtures';

const ASKED = 'Looks good. Get Codex to check the plan, then have Antigravity build it on the Mac mini.';
const jake = (at: Daemon, op: string, more: Record<string, unknown> = {}) => fetch(`${at.base}/api/v1/command`, { method: 'POST', headers: { Authorization: `Bearer ${at.token}`, 'Content-Type': 'application/json' }, body: JSON.stringify({ type: 'jake', op, ...more }) }).then((it) => it.json());

function seed(home: string): void {
  const db = new DatabaseSync(path.join(home, 'state.db'));
  db.exec('PRAGMA busy_timeout = 10000');
  const ago = (minutes: number) => new Date(Date.now() - minutes * 60_000).toISOString();
  const steps = [
    { what: 'Check the plan for the export', agent: 'codex', changes: false },
    { what: 'Build the export', agent: 'antigravity', on: 'Mac mini', changes: true },
    { what: 'Check what was built', agent: 'codex', changes: false, checks: 2 },
  ];
  db.prepare("INSERT INTO project(id, canonical_key, repo_root, name) VALUES ('demo', 'demo', '/work/shop', 'shop')").run();
  db.prepare("INSERT INTO jake_message(id, text, created_at, session_id) VALUES ('m1', ?, ?, '')").run(ASKED, ago(9));
  // It waits for the person, so nothing starts here.
  db.prepare("INSERT INTO jake_task(id, source, external_id, project_id, ticket_key, title, body_redacted, template, status, wait_json, wanted_json, started_at, created_at, updated_at) VALUES ('t1', 'local', 't1', 'demo', 'T1', 'Export', '', 'implement_only', 'waiting', ?, ?, ?, ?, ?)")
    .run(JSON.stringify({ reason: 'approval' }), JSON.stringify({ said: ASKED, steps }), ago(9), ago(9), ago(2));
  const step = db.prepare("INSERT INTO jake_step(id, task_id, kind, seq, agent, run_id, machine_id, started_at, finished_at, verdict, place, round, state, report, chat) VALUES (?, 't1', ?, ?, ?, ?, ?, ?, ?, 'Finished.', ?, ?, 'done', ?, ?)");
  step.run('t1/1', 'investigate', 1, 'codex', 'run-1', null, ago(8), ago(7), 1, 1, 'Fine.', 'run-1');
  step.run('t1/2', 'implement', 2, 'antigravity', 'run-2', 'mini', ago(7), ago(4), 2, 1, 'Built.', 'run-2');
  step.run('t1/3', 'verify', 3, 'codex', 'run-3', null, ago(4), ago(2), 3, 1, 'An empty cart crashes.\nVERDICT: changes needed', 'run-3');
  db.prepare("INSERT INTO session(id, agent, surface, project_id, title, state, started_at, last_event_at) VALUES ('codex:one', 'codex', 'cli', 'demo', 'Check the plan', 'idle', ?, ?)").run(ago(8), ago(7));
  db.prepare("INSERT INTO jake_session(run_id, task_id, kind, agent, started_at) VALUES ('run-1', 't1', 'step', 'codex', ?)").run(ago(8));
  db.prepare("INSERT INTO conversation_member(host_id, conversation_id, native_id, position, agent) VALUES ('run-1', 'run-1', 'codex:one', 0, 'codex')").run();
  db.prepare("INSERT INTO chat_event(event_id, session_id, turn_index, role, content, created_at) VALUES ('e1', 'codex:one', 1, 'assistant', 'The plan is fine.', ?)").run(ago(7));
  db.prepare("INSERT INTO jake_event(id, source, kind, external_id, title, labels_json, payload_redacted, updated_at, seen_at) VALUES (1, 'local', 'approval_waiting', 't1', 'Export', '[]', 'Codex', ?, ?)").run(ago(8), ago(8));
  db.prepare("INSERT INTO jake_brief_item(id, event_id, kind, task_id, created_at, dismissed_at) VALUES (1, 1, 'working', 't1', ?, ?)").run(ago(8), ago(8));
  db.close();
}

let daemon: Daemon;
test.beforeAll(async () => {
  daemon = await startDaemon({ noAgents: true });
  await jake(daemon, 'meet', { on: false });
  seed(daemon.home);
});
test.afterAll(async () => { await daemon.stop(); });

const open = async (page: Page) => {
  await page.goto(`${daemon.consoleUrl}#jake`);
  const steps = page.getByRole('list', { name: 'Steps' });
  await expect(steps).toBeVisible();
  return steps;
};

test('one message shows who does what, where, and how it stands', async ({ page }) => {
  const steps = await open(page);
  const rows = steps.getByRole('listitem');
  await expect(rows).toHaveCount(3);
  await expect(rows.nth(0)).toContainText('Codex');
  await expect(rows.nth(0)).toContainText('Done');
  await expect(rows.nth(1)).toContainText('Antigravity on Mac mini');
  await expect(rows.nth(1)).toContainText('Build the export');
  await expect(rows.nth(2)).toContainText('Wants changes');
  for (const theme of ['light', 'dark'] as const) {
    await setTheme(page, theme);
    for (const width of [1280, 390, 320]) {
      await page.setViewportSize({ width, height: 844 });
      expect(await steps.evaluate((el) => el.scrollWidth <= el.clientWidth && el.getBoundingClientRect().right <= innerWidth), `${width}`).toBe(true);
      if (process.env.JAKE_SHOTS) { await page.waitForTimeout(400); await page.screenshot({ path: `${process.env.JAKE_SHOTS}/steps-${theme}-${width}.png` }); }
    }
    const found = await new AxeBuilder({ page }).include('.jake-steps').analyze();
    expect(found.violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.target).join(' ')}`), theme).toEqual([]);
  }
});

test('a tap opens the chat of a step', async ({ page }) => {
  const steps = await open(page);
  await steps.getByRole('button', { name: /Check the plan/ }).click();
  await expect(page.getByText('The plan is fine.')).toBeVisible();
});

test('the chat of a step on another computer is read and answered in a panel', async ({ page }) => {
  const said = [{ id: 'a', mine: false, text: 'I build it **now**.', at: new Date().toISOString() }];
  const asked: unknown[] = [];
  await page.route('**/api/v1/command', async (route) => {
    const request = route.request().postDataJSON() as { type?: string; op?: string; step?: string; text?: string };
    if (request.type !== 'jake') return route.fallback();
    if (request.op === 'step_chat') {
      asked.push(request.step);
      if (request.text) said.push({ id: 'b', mine: true, text: request.text, at: new Date().toISOString() });
      return route.fulfill({ json: { type: 'jake', on: 'Mac mini', busy: true, messages: said } });
    }
    const reply = await route.fetch();
    const state = await reply.json();
    // That computer is on his list.
    if (state.tasks?.[0]?.rows) state.tasks[0].rows[1].machine = 'mini';
    return route.fulfill({ response: reply, json: state });
  });
  const steps = await open(page);
  const row = steps.getByRole('button', { name: /Build the export/ });
  await row.click();
  const panel = page.getByRole('dialog', { name: 'Antigravity on Mac mini' });
  await expect(panel.getByText('I build it now.')).toBeVisible();
  expect(asked[0]).toBe('t1/2');
  await panel.getByRole('textbox').fill('Use a semicolon');
  await panel.getByRole('textbox').press('Enter');
  await expect(panel.getByText('Use a semicolon')).toBeVisible();
  await expect(panel.getByRole('textbox')).toHaveValue('');
  for (const width of [1280, 390]) {
    await page.setViewportSize({ width, height: 844 });
    if (process.env.JAKE_SHOTS) { await page.waitForTimeout(300); await page.screenshot({ path: `${process.env.JAKE_SHOTS}/panel-${width}.png` }); }
  }
  const found = await new AxeBuilder({ page }).include('.step-chat').analyze();
  expect(found.violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.target).join(' ')}`)).toEqual([]);
  await page.keyboard.press('Escape');
  await expect(panel).toHaveCount(0);
  await expect(row).toBeFocused();
});
