import { expect, test } from './fixtures';
import type { Page } from '@playwright/test';

const step = (name: string, state: string, detail = '') => ({ name, state, detail });
const base = {
  lead_id: 'lead',
  provider: 'codex',
  last_output_at: new Date().toISOString(),
  limit_used_pct: 72,
  worktree_path: 'C:/Users/me/.gnomcode/worktrees/wkr-1',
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
];

async function mockWorkers(page: Page, seen: Record<string, unknown>[]) {
  await page.route('**/api/v1/command', async (route) => {
    const req = route.request().postDataJSON() as Record<string, unknown> | null;
    const type = String(req?.type ?? '');
    if (!type.startsWith('workers_')) { await route.continue(); return; }
    seen.push(req as Record<string, unknown>);
    const json = (body: unknown) => route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify(body) });
    if (type === 'workers_list') return json({ type, workers: workersFixture(), agents, auto_merge: false });
    if (type === 'workers_of') return json({ type, worker_of: null });
    if (type === 'workers_start') {
      if (req?.agent === 'codex') {
        return json({ type, ok: false, refused: { message: 'codex was not started: its codex weekly limit is 90% used, past your stop threshold of 85%. Wait until it resets, or raise the threshold in Settings under Workers.', alternatives: [{ agent: 'claude-code', used_pct: 20, stop_pct: 90 }] } });
      }
      return json({ type, ok: true, worker: workersFixture()[0] });
    }
    if (type === 'workers_stop') return json({ type, ok: true, worker: { ...workersFixture()[0], state: 'stopped' } });
    if (type === 'workers_step') return json({ type, ok: true });
    return json({ type: 'error', message: 'Unexpected worker command.' });
  });
}

async function openLead(page: Page, openApp: () => Promise<void>, phone: boolean) {
  await openApp();
  if (phone) await page.getByRole('button', { name: 'Show sidebar' }).click();
  const row = page.locator('.chat-row').first();
  await expect(row).toBeVisible();
  await row.click();
  if (phone) await page.getByRole('button', { name: 'Show overview' }).click();
  return page.getByRole('complementary', { name: 'Overview' });
}

test.describe('Lead chat workers', () => {
  test('desktop: list, refusal with alternative, stop, and pipeline click', async ({ page, openApp }) => {
    const seen: Record<string, unknown>[] = [];
    await mockWorkers(page, seen);
    const overview = await openLead(page, openApp, false);

    await overview.getByRole('button', { name: /^Workers/ }).click();
    await expect(overview.getByRole('button', { name: /^Workers.*2 running/ })).toBeVisible();

    const fieldLeft = (await page.getByLabel('Task').boundingBox())!.x;
    const switchLeft = (await page.getByRole('switch', { name: 'Merge finished workers automatically' }).boundingBox())!.x;
    expect(Math.abs(switchLeft - fieldLeft)).toBeLessThan(2);

    const running = page.getByRole('article', { name: 'Codex worker' });
    await expect(running).toContainText('Running');
    await expect(running).toContainText('Editing src/export.ts');
    await expect(running).toContainText('3m');
    await expect(running).toContainText('72% used');
    await expect(running).toContainText('worker/add-the-export-button-1a2b3c');
    const stalled = page.getByRole('article', { name: 'Antigravity worker' });
    await expect(stalled).toContainText('Stalled');
    await expect(stalled).toContainText('No new output for a while.');
    await expect(stalled.getByRole('button', { name: 'Retry' })).toBeVisible();

    // The picker says up front that Codex is past its stop.
    await page.getByRole('combobox', { name: 'Worker agent' }).click();
    await expect(page.getByRole('option', { name: /Codex \(90% used, over its 85% stop\)/ })).toBeVisible();
    await page.getByRole('option', { name: /Codex/ }).click();
    await page.getByLabel('Task').fill('Write the changelog');
    await page.getByRole('button', { name: 'Start worker' }).click();
    const refusal = page.getByRole('alert').filter({ hasText: 'Not started: over the stop threshold.' });
    await expect(refusal).toContainText('90% used');
    await expect(refusal).toContainText('85%');
    await refusal.getByRole('button', { name: /Use Claude Code \(20% used\)/ }).click();
    await expect.poll(() => seen.filter((r) => r.type === 'workers_start' && r.agent === 'claude-code').length).toBe(1);

    await running.getByRole('button', { name: 'Stop' }).click();
    await expect.poll(() => seen.some((r) => r.type === 'workers_stop' && r.id === 'w-run')).toBe(true);

    const done = page.getByRole('article', { name: 'Claude Code worker' }).filter({ hasText: 'Fix the flaky test' });
    await expect(done.getByRole('list', { name: 'After it finished' })).toContainText('Project checks');
    await expect(done).toContainText('`npm test` passed in 12s.');
    await expect(done.getByRole('button', { name: 'Merge' })).toHaveCount(0);
    await done.getByRole('button', { name: 'Open PR' }).click();
    await expect.poll(() => seen.some((r) => r.type === 'workers_step' && r.step === 'pr' && r.id === 'w-done')).toBe(true);
  });

  test('a Claude worker that is not signed in says so and hides the terminal text', async ({ page, openApp }) => {
    await mockWorkers(page, []);
    const overview = await openLead(page, openApp, false);
    await overview.getByRole('button', { name: /^Workers/ }).click();
    const card = page.getByRole('article', { name: 'Claude Code worker' }).filter({ hasText: 'Add the launch doc' });
    await expect(card).toContainText('Claude is not signed in on this computer. Run `claude` once in a terminal to sign in, then retry.');
    await expect(card).not.toContainText('Syntax theme');
  });

  test('phone (390px): workers fit without horizontal overflow', async ({ page, openApp }) => {
    await page.setViewportSize({ width: 390, height: 844 });
    const seen: Record<string, unknown>[] = [];
    await mockWorkers(page, seen);
    const overview = await openLead(page, openApp, true);
    await overview.getByRole('button', { name: /^Workers/ }).click();
    await expect(page.getByRole('article', { name: 'Codex worker' })).toBeVisible();
    const fits = await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth + 1);
    expect(fits).toBe(true);
  });
});
