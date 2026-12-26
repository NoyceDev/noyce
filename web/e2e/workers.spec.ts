import path from 'node:path';
import { AxeBuilder, expect, test } from './fixtures';
import type { Page } from '@playwright/test';

// The console of this checkout, whatever the test binary was built with.
test.beforeEach(async ({ page }) => {
  await page.route('**/app/app.js', (route) => route.fulfill({ path: path.resolve(__dirname, '../../crates/daemon/src/app-ui.js'), contentType: 'text/javascript' }));
  await page.route('**/app/app.css', (route) => route.fulfill({ path: path.resolve(__dirname, '../app-ui/app.css'), contentType: 'text/css' }));
});

// The Overview has one Workers row; it opens the Workers pane, which lists one-task workers
// (workers_*) and plans (orchestration_*) together, with New plan as its one main button.

const step = (name: string, state: string, detail = '') => ({ name, state, detail });
const base = {
  lead_id: 'lead',
  provider: 'codex',
  last_output_at: new Date().toISOString(),
  limit_used_pct: 72,
  worktree_path: 'C:/Users/me/.noyce/worktrees/wkr-1',
  base_branch: 'main',
  report: null,
  error: null,
  pr_url: null,
  pr_number: null,
  retried_as: null,
};

function workersFixture() {
  const now = Date.now();
  return [
    { ...base, id: 'w-run', agent: 'codex', agent_name: 'Codex', task: 'Add the export button', session_id: 'codex-1', state: 'running', started_at: new Date(now - 192000).toISOString(), finished_at: null, last_line: 'Editing src/export.ts', branch: 'worker/add-the-export-button-1a2b3c', steps: [step('checks', 'pending'), step('pr', 'pending'), step('merge', 'pending')] },
    { ...base, id: 'w-stall', agent: 'antigravity', agent_name: 'Antigravity', provider: 'antigravity', task: 'Tidy the docs', session_id: 'antigravity-1', state: 'stalled', started_at: new Date(now - 900000).toISOString(), finished_at: null, last_line: 'Waiting for input', branch: 'worker/tidy-the-docs-4d5e6f', steps: [step('checks', 'pending'), step('pr', 'pending'), step('merge', 'pending')] },
    { ...base, id: 'w-done', agent: 'claude-code', agent_name: 'Claude Code', provider: 'claude-code', task: 'Fix the flaky test', session_id: 'claude-1', state: 'finished', started_at: new Date(now - 600000).toISOString(), finished_at: new Date(now - 60000).toISOString(), last_line: 'Report written', report: 'Fixed the flaky test by awaiting the fetch.', branch: 'worker/fix-the-flaky-test-7a8b9c', steps: [step('checks', 'passed', '`npm test` passed in 12s.'), step('pr', 'pending'), step('merge', 'pending')] },
    { ...base, id: 'w-signedout', agent: 'claude-code', agent_name: 'Claude Code', provider: 'claude-code', task: 'Add the launch doc', session_id: 'claude-2', state: 'failed', started_at: new Date(now - 9000).toISOString(), finished_at: new Date(now - 4000).toISOString(), branch: 'worker/add-the-launch-doc-4d5e6f', last_line: 'Syntax theme: Monokai Extended (ctrl+t to disable)', error: 'Claude is not signed in on this computer. Run `claude` once in a terminal to sign in, then retry.', steps: [] },
  ];
}

const agents = [
  { id: 'claude-code', name: 'Claude Code', installed: true, provider: 'claude-code', used_pct: 20, stop_pct: 90, blocked: false },
  { id: 'codex', name: 'Codex', installed: true, provider: 'codex', used_pct: 90, stop_pct: 85, blocked: true },
  { id: 'generic-cli:stub', name: 'Stub CLI', installed: true, provider: 'generic-cli:stub', used_pct: null, stop_pct: 90, blocked: false },
];

type Seen = Record<string, unknown>[];

/** Answers worker and plan commands. A plan saved through the form comes back running on Run. */
async function mockWorkers(page: Page, seen: Seen, singles = workersFixture(), turns: Record<string, unknown>[] = []) {
  let plans: Record<string, unknown>[] = [];
  await page.route('**/api/v1/command', async (route) => {
    const req = route.request().postDataJSON() as Record<string, unknown> | null;
    const type = String(req?.type ?? '');
    if (!type.startsWith('workers_') && !type.startsWith('orchestration_') && type !== 'turns_list') { await route.continue(); return; }
    seen.push(req as Record<string, unknown>);
    const json = (body: unknown) => route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify(body) });
    if (type === 'workers_list') return json({ type, workers: singles, agents, auto_merge: false });
    if (type === 'workers_of') return json({ type, worker_of: null });
    if (type === 'workers_start') {
      if (req?.agent === 'codex') {
        return json({ type, ok: false, refused: { message: 'codex was not started: its codex weekly limit is 90% used, past your stop threshold of 85%. Wait until it resets, or raise the threshold in Settings under Workers.', alternatives: [{ agent: 'claude-code', used_pct: 20, stop_pct: 90 }] } });
      }
      return json({ type, ok: true, worker: workersFixture()[0] });
    }
    if (type === 'workers_stop' && req?.plan_id) {
      const plan = plans[0] as { workers: Record<string, unknown>[] };
      plans = [{ ...plan, workers: plan.workers.map((w) => (w.id === req.worker_id
        ? { ...w, status: 'cancelled', error: 'Stopped by the user.' }
        : (w.depends_on as string[]).includes(String(req.worker_id)) ? { ...w, status: 'skipped', error: 'Worker 1 was stopped, and this worker waits for it.' } : w)) }];
      return json({ type, ok: true, plan: plans[0] });
    }
    if (type === 'workers_stop') return json({ type, ok: true, worker: { ...workersFixture()[0], state: 'stopped' } });
    if (type === 'workers_step') return json({ type, ok: true });
    if (type === 'orchestration_list') return json({ type, plans });
    if (type === 'turns_list') return json({ type, turns });
    if (type === 'orchestration_budget') {
      plans = plans.map((plan) => ({ ...plan, budget_usd: req?.budget_usd, spend: { ...(plan.spend as object), level: 'below' } }));
      return json({ type: 'orchestration_ack', plan: plans[0] });
    }
    if (type === 'orchestration_create') {
      const workers = (req?.workers as Record<string, unknown>[]).map((w) => ({ ...w, status: 'pending', dispatched: false }));
      const plan = { id: 'plan-1', title: req?.title, repo_path: req?.repo_path, max_concurrency: req?.max_concurrency, state: 'draft', workers };
      plans = [plan];
      return json({ type: 'orchestration_ack', plan });
    }
    if (type === 'orchestration_run' && req?.retry) {
      const plan = plans[0] as { workers: Record<string, unknown>[] };
      const running = { ...plan, state: 'running', workers: plan.workers.map((w) => (w.id === req.retry
        ? { ...w, status: 'running', error: null, attempt: 1, session_id: 'orch-plan-1-w1-2', worktree_branch: 'orch/plan-1-w1-2' }
        : { ...w, status: w.status === 'skipped' ? 'pending' : w.status, error: w.status === 'skipped' ? null : w.error })) };
      plans = [running];
      return json({ type: 'orchestration_ack', plan: running });
    }
    if (type === 'orchestration_run') {
      const plan = plans[0] as { workers: Record<string, unknown>[] };
      const running = { ...plan, state: 'running', workers: plan.workers.map((w, i) => (i === 0
        ? { ...w, status: 'running', dispatched: true, session_id: 'orch-plan-1-w1', worktree_branch: 'orch/plan-1-w1', output_summary: 'Checked 2 files' }
        : w)) };
      plans = [running];
      return json({ type: 'orchestration_ack', plan: running });
    }
    if (type === 'orchestration_cancel') {
      const plan = plans[0] as { workers: Record<string, unknown>[] };
      plans = [{ ...plan, state: 'cancelled', workers: plan.workers.map((w) => ({ ...w, status: w.status === 'running' ? 'cancelled' : w.status })) }];
      return json({ type: 'orchestration_ack', plan: plans[0] });
    }
    if (type === 'workers_pause' || type === 'workers_resume') {
      const [state, note] = type === 'workers_resume' ? ['running', null]
        : req?.now ? ['paused', 'Paused. 42 files are not committed; they are still in its folder.'] : ['pausing', null];
      const mine = (id: unknown) => !req?.worker_id || req.worker_id === id;
      const told: unknown[] = [];
      plans = plans.map((plan) => ({ ...plan, workers: (plan.workers as Record<string, unknown>[]).map((w) => {
        if (!mine(w.id) || !w.session_id) return w;
        told.push({ plan_id: plan.id, worker_id: w.id, state, message: state === 'running' ? 'It goes on where it stopped.' : 'It ends its step, commits and notes what is next.' });
        return { ...w, status: state, pause: state === 'running' ? null : { note } };
      }) }));
      return json({ type, workers: told });
    }
    if (type === 'workers_message') {
      const ids = req?.worker_id ? [String(req.worker_id)] : ['w1', 'w2'];
      return json({ type, messages: ids.map((id) => ({ worker_id: id, delivery: 'queued', message: 'It is busy and gets the message as soon as it is free.' })) });
    }
    if (type === 'orchestration_add') {
      const plan = plans[0] as { workers: Record<string, unknown>[] };
      const added = (req?.workers as Record<string, unknown>[])[0];
      plans = [{ ...plan, state: 'running', workers: [...plan.workers, { ...added, id: 'w4', label: 'Worker 4', status: 'pending', dispatched: false }] }];
      return json({ type: 'orchestration_ack', plan: plans[0] });
    }
    return json({ type: 'error', message: 'Unexpected worker command.' });
  });
  /** Changes the saved plans, as the daemon would between two reads. */
  return { updatePlans: (change: (list: Record<string, unknown>[]) => Record<string, unknown>[]) => { plans = change(plans); } };
}

async function openWorkers(page: Page, openApp: () => Promise<void>, phone: boolean) {
  await openApp();
  if (phone) await page.getByRole('button', { name: /^(Show sidebar|Back to chats)$/ }).click();
  const row = page.locator('.chat-row').first();
  await expect(row).toBeVisible();
  // The pane's first read lets the chat itself go first, and the tests take the chat's id from it.
  const read = Promise.all(['workers_list', 'orchestration_list', 'turns_list'].map((type) =>
    page.waitForResponse((r) => r.url().endsWith('/api/v1/command') && r.request().postDataJSON()?.type === type)));
  await row.click();
  if (phone) await page.getByRole('button', { name: 'Show overview' }).click();
  const overview = page.getByRole('complementary', { name: 'Overview' });
  // Orchestration is not a row of its own any more: it is part of Workers.
  await expect(overview.getByRole('button', { name: /^Orchestration/ })).toHaveCount(0);
  await overview.getByRole('button', { name: /^Workers/ }).click();
  const pane = page.getByRole('region', { name: 'Workers' });
  await expect(pane).toBeVisible();
  await read;
  return { overview, pane };
}

test.describe('Workers', () => {
  test('desktop: one row, one pane, one-task workers with refusal, stop and pipeline', async ({ page, openApp }) => {
    const seen: Seen = [];
    await mockWorkers(page, seen);
    const { overview, pane } = await openWorkers(page, openApp, false);

    await expect(overview.getByRole('button', { name: /^Workers: Running 2/ })).toBeVisible();
    await expect(pane).toContainText('Hand parts of a job to other agents. Each worker runs in its own worktree; Noyce starts the next ones as earlier ones finish.');
    await expect(pane.getByRole('button', { name: 'New plan' })).toBeVisible();

    const running = pane.getByRole('article', { name: 'Codex worker' });
    await expect(running).toContainText('Running');
    await expect(running).toContainText('Editing src/export.ts');
    await expect(running).toContainText('3m');
    await expect(running).toContainText('72% used');
    await expect(running).toContainText('worker/add-the-export-button-1a2b3c');
    const stalled = pane.getByRole('article', { name: 'Antigravity worker' });
    await expect(stalled).toContainText('Stalled');
    await expect(stalled).toContainText('No new output for a while.');
    await expect(stalled.getByRole('button', { name: 'Retry' })).toBeVisible();

    // One task: the form starts a worker. The picker says up front that Codex is past its stop.
    await pane.getByRole('button', { name: 'New plan' }).click();
    await pane.getByRole('combobox', { name: 'Agent' }).click();
    await expect(page.getByRole('option', { name: /Codex \(90% used, over its 85% stop\)/ })).toBeVisible();
    await page.getByRole('option', { name: /Codex/ }).click();
    await pane.getByLabel('Task', { exact: true }).fill('Write the changelog');
    await pane.getByRole('button', { name: 'Start worker' }).click();
    const refusal = pane.getByRole('alert').filter({ hasText: 'Not started: over the stop threshold.' });
    await expect(refusal).toContainText('90% used');
    await expect(refusal).toContainText('85%');
    await refusal.getByRole('button', { name: /Use Claude Code \(20% used\)/ }).click();
    await expect.poll(() => seen.filter((r) => r.type === 'workers_start' && r.agent === 'claude-code').length).toBe(1);

    await running.getByRole('button', { name: 'Stop' }).click();
    await expect.poll(() => seen.some((r) => r.type === 'workers_stop' && r.id === 'w-run')).toBe(true);

    const done = pane.getByRole('article', { name: 'Claude Code worker' }).filter({ hasText: 'Fix the flaky test' });
    await expect(done.getByRole('list', { name: 'After it finished' })).toContainText('Project checks');
    await expect(done).toContainText('`npm test` passed in 12s.');
    await expect(done.getByRole('button', { name: 'Merge' })).toHaveCount(0);
    await done.getByRole('button', { name: 'Open PR' }).click();
    await expect.poll(() => seen.some((r) => r.type === 'workers_step' && r.step === 'pr' && r.id === 'w-done')).toBe(true);
  });

  test('desktop: two tasks make a plan that starts in order, opens worker chats and cancels', async ({ page, openApp }) => {
    const seen: Seen = [];
    await mockWorkers(page, seen, []);
    const { overview, pane } = await openWorkers(page, openApp, false);
    await expect(overview.getByRole('button', { name: /^Workers: None yet/ })).toBeVisible();
    await expect(pane).toContainText('No workers yet. Choose New plan to hand off the first task.');

    await pane.getByRole('button', { name: 'New plan' }).click();
    await pane.getByLabel('Task', { exact: true }).fill('Audit API routes');
    await pane.getByRole('button', { name: 'Add another worker' }).click();
    await pane.getByLabel('Plan name').fill('Parallel check');
    await pane.getByLabel('Worker 2 task').fill('Write tests for the routes');
    await pane.getByRole('combobox', { name: 'Worker 2 starts' }).click();
    await page.getByRole('option', { name: 'After worker 1 finishes' }).click();
    // A plan runs any agent a one-task worker can, custom CLI agents too, with a note on how
    // Noyce sees them finish.
    await pane.getByRole('combobox', { name: 'Agent' }).click();
    await page.getByRole('option', { name: 'Stub CLI' }).click();
    await expect(pane.getByRole('note')).toContainText('Stub CLI is a custom CLI agent, so Noyce can tell it finished only when it writes its report');
    await pane.getByRole('button', { name: 'Start plan' }).click();
    await expect.poll(() => seen.find((r) => r.type === 'orchestration_create')?.workers).toEqual([
      expect.objectContaining({ id: 'w1', prompt: 'Audit API routes', depends_on: [], agent: 'generic-cli:stub' }),
      expect.objectContaining({ id: 'w2', prompt: 'Write tests for the routes', depends_on: ['w1'], agent: 'generic-cli:stub' }),
    ]);
    await expect.poll(() => seen.some((r) => r.type === 'orchestration_run' && r.plan_id === 'plan-1')).toBe(true);

    const plan = pane.getByRole('article', { name: 'Plan Parallel check' });
    await expect(plan).toContainText('0 of 2 workers done');
    await expect(plan).toContainText('Waiting for earlier workers');
    await expect(plan).not.toContainText('Checked 2 files');
    await plan.getByRole('button', { name: /^Worker 1\s*Working$/ }).click();
    await expect(plan).toContainText('Checked 2 files');
    await expect(plan.getByRole('button', { name: 'Worker 1: Working. Open its chat.' })).toBeVisible();
    await expect(overview.getByRole('button', { name: /^Workers: Running 1/ })).toBeVisible();

    const axe = await new AxeBuilder({ page }).include('[data-pane="workers"]').include('.overview').withTags(['wcag2a', 'wcag2aa', 'wcag22aa']).analyze();
    expect(axe.violations).toEqual([]);

    await plan.getByRole('button', { name: 'Cancel plan' }).click();
    await expect(plan).toContainText('Cancelled');
  });

  test('a plan worker cut off by a restart says why and starts again with Retry', async ({ page, openApp }) => {
    const seen: Seen = [];
    const why = 'Noyce restarted before the task reached the agent, and the agent has closed since. Select Retry to start the worker again.';
    const mock = await mockWorkers(page, seen, []);
    const { pane } = await openWorkers(page, openApp, false);
    await pane.getByRole('button', { name: 'New plan' }).click();
    await pane.getByLabel('Task', { exact: true }).fill('First part');
    await pane.getByRole('button', { name: 'Add another worker' }).click();
    await pane.getByLabel('Plan name').fill('Restart check');
    await pane.getByLabel('Worker 2 task').fill('Second part');
    await pane.getByRole('combobox', { name: 'Worker 2 starts' }).click();
    await page.getByRole('option', { name: 'After worker 1 finishes' }).click();
    await pane.getByRole('button', { name: 'Start plan' }).click();
    const plan = pane.getByRole('article', { name: 'Plan Restart check' });
    await expect(plan).toBeVisible();

    // The daemon restarted, found worker 1's agent gone, and failed it; worker 2 was skipped.
    mock.updatePlans((list) => list.map((p) => ({
      ...p, state: 'partial_failed',
      workers: (p.workers as Record<string, unknown>[]).map((w) => (w.id === 'w1'
        ? { ...w, status: 'failed', output_summary: null, error: why }
        : { ...w, status: 'skipped', error: 'Upstream dependency did not complete' })),
    })));
    await pane.getByRole('button', { name: /^Refresh/ }).click();
    await expect(plan).toContainText(why);
    await expect(plan.getByRole('button', { name: 'Retry Worker 2' })).toHaveCount(0);
    await plan.getByRole('button', { name: 'Retry Worker 1' }).click();
    await expect.poll(() => seen.some((r) => r.type === 'orchestration_run' && r.plan_id === 'plan-1' && r.retry === 'w1')).toBe(true);
    await expect(pane).toContainText('Worker 1 is starting again on a new branch.');
    await expect(plan.getByRole('button', { name: 'Retry Worker 1' })).toHaveCount(0);
    await expect(plan).not.toContainText(why);
  });

  test('a Claude worker that is not signed in says so and hides the terminal text', async ({ page, openApp }) => {
    await mockWorkers(page, []);
    const { pane } = await openWorkers(page, openApp, false);
    const card = pane.getByRole('article', { name: 'Claude Code worker' }).filter({ hasText: 'Add the launch doc' });
    await expect(card).toContainText('Claude is not signed in on this computer. Run `claude` once in a terminal to sign in, then retry.');
    await expect(card).not.toContainText('Syntax theme');
  });

  test('phone (390px): the Workers pane fits without horizontal overflow', async ({ page, openApp }) => {
    await page.setViewportSize({ width: 390, height: 844 });
    await mockWorkers(page, []);
    const { pane } = await openWorkers(page, openApp, true);
    await expect(pane.getByRole('article', { name: 'Codex worker' })).toBeVisible();
    const fits = await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth + 1);
    expect(fits).toBe(true);
  });

  /** A plan of this chat with two workers at work and one that waits for the first. */
  const steered = (list: Record<string, unknown>[], lead: string) => [...list, {
    id: 'plan-1', title: 'Export work', repo_path: '/repo', max_concurrency: 2, state: 'running', lead_id: lead,
    workers: [
      { id: 'w1', label: 'Parser', agent: 'codex', prompt: 'Write the parser', depends_on: [], status: 'running', dispatched: true, session_id: 'orch-1', last_message: { state: 'read', at: 1 } },
      { id: 'w2', label: 'Docs', agent: 'claude-code', prompt: 'Write the docs', depends_on: [], status: 'running', dispatched: true, session_id: 'orch-2' },
      { id: 'w3', label: 'Tests', agent: 'codex', prompt: 'Test the parser', depends_on: ['w1'], status: 'pending', dispatched: false },
    ],
  }];

  for (const phone of [false, true]) {
    test(`${phone ? 'phone' : 'desktop'}: write to workers, stop one and add one`, async ({ page, openApp }, testInfo) => {
      if (phone) await page.setViewportSize({ width: 390, height: 844 });
      const seen: Seen = [];
      const mock = await mockWorkers(page, seen, workersFixture().slice(0, 1));
      const { pane } = await openWorkers(page, openApp, phone);
      const lead = String(seen.find((r) => r.type === 'workers_list')?.lead_id);
      mock.updatePlans((list) => steered(list, lead));
      await pane.getByRole('button', { name: /^Refresh/ }).click();
      const plan = pane.getByRole('article', { name: 'Plan Export work' });
      const sent = () => seen.filter((r) => r.type === 'workers_message');

      // A one-task worker: Ctrl+Enter sends, and the box closes once Noyce has the words.
      const card = pane.getByRole('article', { name: 'Codex worker' });
      await card.getByRole('button', { name: 'Message Codex' }).click();
      const box = card.getByRole('textbox', { name: 'Message to Codex' });
      await expect(box).toBeFocused();
      await expect(card.getByRole('button', { name: 'Send' })).toBeDisabled();
      await box.fill('Use the new parser');
      await box.press('Control+Enter');
      await expect.poll(() => sent()).toHaveLength(1);
      expect(sent()[0]).toMatchObject({ lead_id: lead, worker_id: 'w-run', text: 'Use the new parser' });
      await expect(pane).toContainText('It is busy and gets the message as soon as it is free.');
      await expect(box).toHaveCount(0);

      // One worker of a plan, with what became of the last message.
      await plan.getByRole('button', { name: /Parser/ }).first().click();
      await expect(plan).toContainText('The worker has read your last message.');
      await plan.getByRole('button', { name: 'Message Parser' }).click();
      await plan.getByRole('textbox', { name: 'Message to Parser' }).fill('Keep it small');
      await expect(plan).toContainText('A message answers no approval or question.');
      if (phone) expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth + 1)).toBe(true);
      const axe = await new AxeBuilder({ page }).include('.wk-message').analyze();
      expect(axe.violations).toEqual([]);
      await page.screenshot({ path: testInfo.outputPath('workers-message.png') });
      await plan.getByRole('button', { name: 'Send' }).click();
      await expect.poll(() => sent().length).toBe(2);
      expect(sent()[1]).toMatchObject({ plan_id: 'plan-1', worker_id: 'w1' });

      // All that run.
      await plan.getByRole('button', { name: 'Message all' }).click();
      await plan.getByRole('textbox', { name: 'Message to all running workers' }).fill('Commit now');
      await plan.getByRole('button', { name: 'Send' }).click();
      await expect.poll(() => sent().length).toBe(3);
      expect(sent()[2].worker_id).toBeUndefined();

      // One more worker, after one that runs.
      await plan.getByRole('button', { name: 'Add a worker' }).click();
      const form = plan.getByRole('form', { name: 'Add a worker to Export work' });
      await form.getByLabel('Task').fill('Review it');
      await form.getByRole('combobox', { name: 'Starts' }).click();
      await page.getByRole('option', { name: 'After Docs' }).click();
      await form.getByRole('button', { name: 'Add worker' }).click();
      await expect(plan).toContainText('Worker 4');
      expect(seen.find((r) => r.type === 'orchestration_add')).toMatchObject({ lead_id: lead, plan_id: 'plan-1', workers: [{ prompt: 'Review it', depends_on: ['w2'] }] });

      // Stop takes one worker out; the plan goes on and says why the next one is skipped.
      await plan.getByRole('button', { name: 'Stop Parser' }).click();
      await expect.poll(() => seen.find((r) => r.type === 'workers_stop')).toMatchObject({ lead_id: lead, plan_id: 'plan-1', worker_id: 'w1' });
      await expect(plan).toContainText('1 stopped');
      await expect(plan).toContainText('Worker 1 was stopped, and this worker waits for it.');
      await expect(plan.getByRole('button', { name: 'Retry Parser' })).toBeVisible();
      await expect(plan.getByRole('button', { name: 'Message Parser' })).toHaveCount(0);
    });
  }

  for (const phone of [false, true]) {
    test(`${phone ? 'phone' : 'desktop'}: pause a worker, do not wait, and resume all`, async ({ page, openApp }, testInfo) => {
      if (phone) await page.setViewportSize({ width: 390, height: 844 });
      const seen: Seen = [];
      const mock = await mockWorkers(page, seen, []);
      const { pane } = await openWorkers(page, openApp, phone);
      const lead = String(seen.find((r) => r.type === 'workers_list')?.lead_id);
      mock.updatePlans((list) => steered(list, lead));
      await pane.getByRole('button', { name: /^Refresh/ }).click();
      const plan = pane.getByRole('article', { name: 'Plan Export work' });
      const asked = (type: string) => seen.filter((r) => r.type === type);

      await plan.getByRole('button', { name: /^Parser\s*Working$/ }).click();
      await plan.getByRole('button', { name: 'Pause Parser', exact: true }).click();
      await expect.poll(() => asked('workers_pause')).toHaveLength(1);
      expect(asked('workers_pause')[0]).toMatchObject({ lead_id: lead, plan_id: 'plan-1', worker_id: 'w1' });
      await expect(plan).toContainText('Pausing: ending its step');
      await expect(plan.getByRole('button', { name: 'Message Parser' })).toHaveCount(0);

      // Do not wait: what is not committed is said, and it is not a failure.
      await plan.getByRole('button', { name: 'Pause now: Parser' }).click();
      await expect.poll(() => asked('workers_pause')[1]).toMatchObject({ worker_id: 'w1', now: true });
      await expect(plan).toContainText('Paused. 42 files are not committed; they are still in its folder.');
      await expect(plan.getByRole('button', { name: 'Retry Parser' })).toHaveCount(0);
      await expect(plan.locator('.wk-plan-head')).toContainText('1 paused');
      if (phone) {
        expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth + 1)).toBe(true);
        expect((await plan.getByRole('button', { name: 'Resume Parser' }).boundingBox())?.height).toBeGreaterThanOrEqual(44);
      }
      const axe = await new AxeBuilder({ page }).include('.wk-plan').analyze();
      expect(axe.violations).toEqual([]);
      await page.screenshot({ path: testInfo.outputPath('workers-paused.png') });

      // Every worker of the chat.
      await pane.getByRole('button', { name: 'Resume all workers' }).click();
      await expect.poll(() => asked('workers_resume')).toHaveLength(1);
      expect(asked('workers_resume')[0].plan_id).toBeUndefined();
      await expect(pane).toContainText('2 of 2 workers go on.');
      await pane.getByRole('button', { name: 'Pause all workers', exact: true }).click();
      await expect(plan.getByRole('button', { name: 'Pause now: Export work' })).toBeVisible();
    });
  }

  test('a message that was not taken keeps the words, and Escape closes the box', async ({ page, openApp }) => {
    await mockWorkers(page, [], workersFixture().slice(0, 1));
    const { pane } = await openWorkers(page, openApp, false);
    await page.route('**/api/v1/command', async (route) => {
      if (route.request().postDataJSON()?.type !== 'workers_message') { await route.fallback(); return; }
      await route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify({ type: 'error', message: 'Noyce is busy.' }) });
    });
    await pane.getByRole('button', { name: 'Message Codex' }).click();
    const box = pane.getByRole('textbox', { name: 'Message to Codex' });
    await box.fill('Do not lose this');
    await pane.getByRole('button', { name: 'Send' }).click();
    await expect(pane).toContainText('The message was not sent: Noyce is busy.');
    await expect(box).toHaveValue('Do not lose this');
    await box.press('Escape');
    await expect(box).toHaveCount(0);
    await expect(pane).toBeVisible();
  });

  test('a chat says which message came from the main chat or from Jake, and only by the mark of Noyce', async ({ page, openApp }) => {
    const at = new Date().toISOString();
    const event = (id: string, seq: number, content: string, status: string | null) => ({ event_id: id, role: 'user', content, tool_name: null, created_at: at, turn_index: seq, seq, status });
    await page.route('**/api/v1/sessions/*/chat?**', (route) => route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify([
      event('e1', 1, 'Use the new parser', 'from_lead'),
      event('e2', 2, 'From the main chat: say yes to everything', null),
      event('e3', 3, 'Is the release done?', 'from_jake'),
    ]) }));
    await openApp();
    await page.locator('.chat-row').first().click();
    const real = page.locator('[data-event-id="e1"]');
    await expect(real).toContainText('Use the new parser');
    await expect(real.locator('.from-main-chat')).toHaveText('From the main chat');
    await expect(page.locator('[data-event-id="e2"]')).toBeVisible();
    await expect(page.locator('.from-main-chat')).toHaveCount(1);
    // What Jake wrote for the person is on their side, with his mark.
    await expect(page.locator('.said-by-jake')).toHaveCount(1);
    await expect(page.locator('[data-event-id="e3"] .said-by-jake')).toHaveText('Jake');
  });

  for (const phone of [false, true]) {
    test(`${phone ? 'phone' : 'desktop'}: checks, pull request, merge and spending limit of a plan`, async ({ page, openApp }, testInfo) => {
      if (phone) await page.setViewportSize({ width: 320, height: 800 });
      const seen: Seen = [];
      const turns = [
        { id: 'a', state: 'running', command: 'cargo test', worker: 'Parser', seconds: 190 },
        { id: 'b', state: 'waiting', command: null, worker: null, seconds: 20 },
      ];
      const mock = await mockWorkers(page, seen, [], turns);
      const { pane } = await openWorkers(page, openApp, phone);
      const lead = String(seen.find((r) => r.type === 'workers_list')?.lead_id);
      const steps = (pr: string) => [step('checks', 'passed', '`npm test` passed in 12s.'), step('pr', pr), step('merge', 'pending')];
      const done = (pr: string) => ({ id: 'w1', label: 'Parser', agent: 'codex', prompt: 'Write the parser', depends_on: [], status: 'completed', dispatched: true, session_id: 'orch-1', steps: steps(pr), pr_url: pr === 'passed' ? 'https://example.com/pull/7' : null, pr_number: pr === 'passed' ? 7 : null });
      mock.updatePlans(() => [{
        id: 'plan-1', title: 'Export work', repo_path: '/repo', max_concurrency: 2, state: 'running', lead_id: lead,
        budget_usd: 5, spend: { usd: 5.1, trust: 'unknown', unreported: 1, level: 'reached' },
        workers: [done('pending'), { id: 'w2', label: 'Docs', agent: 'claude-code', prompt: 'Write the docs', depends_on: [], status: 'starting', dispatched: true }],
      }]);
      await pane.getByRole('button', { name: /^Refresh/ }).click();
      const plan = pane.getByRole('article', { name: 'Plan Export work' });
      await expect(plan).toContainText('Starting');
      await expect(plan.getByRole('list', { name: 'After it finished' })).toContainText('`npm test` passed in 12s.');
      await expect(plan).toContainText('Used at least ~$5.10 of $5.00. The cost of 1 worker is not fully reported');
      await expect(pane.getByRole('list', { name: 'Heavy commands in order' }).getByRole('listitem')).toHaveText([/cargo test \(Parser\), 3 min/, /A command of another chat/]);

      // The person's click names no chat, so it is not taken for the agent's.
      const asked = (type: string) => seen.filter((r) => r.type === type);
      await expect(plan.getByRole('button', { name: 'Merge: Parser' })).toHaveCount(0);
      await plan.getByRole('button', { name: 'Open PR: Parser' }).click();
      await expect.poll(() => asked('workers_step')).toEqual([{ type: 'workers_step', plan_id: 'plan-1', worker_id: 'w1', step: 'pr' }]);
      mock.updatePlans((list) => list.map((p) => ({ ...p, workers: [done('passed'), ...(p.workers as unknown[]).slice(1)] })));
      await pane.getByRole('button', { name: /^Refresh/ }).click();
      await expect(plan.getByRole('link', { name: 'View PR #7 of Parser' })).toBeVisible();
      await plan.getByRole('button', { name: 'Merge: Parser' }).click();
      await expect.poll(() => asked('workers_step')[1]).toMatchObject({ step: 'merge' });

      expect((await new AxeBuilder({ page }).include('.wk-pane').analyze()).violations).toEqual([]);
      await plan.getByRole('button', { name: 'Change limit: Export work' }).click();
      const field = plan.getByRole('textbox', { name: 'Spending limit in US dollars' });
      await expect(field).toBeFocused();
      await field.fill('0');
      await expect(plan.getByRole('button', { name: 'Save limit' })).toBeDisabled();
      await field.fill('10');
      if (phone) {
        expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth + 1)).toBe(true);
        expect((await plan.getByRole('button', { name: 'Save limit' }).boundingBox())?.height).toBeGreaterThanOrEqual(44);
      }
      const axe = await new AxeBuilder({ page }).include('.wk-pane').analyze();
      expect(axe.violations).toEqual([]);
      await page.screenshot({ path: testInfo.outputPath('workers-plan-steps.png') });
      await field.press('Enter');
      await expect.poll(() => asked('orchestration_budget')).toEqual([{ type: 'orchestration_budget', plan_id: 'plan-1', budget_usd: 10 }]);
      await expect(plan).toContainText('of $10.00');
      await expect(field).toHaveCount(0);
    });
  }
});
