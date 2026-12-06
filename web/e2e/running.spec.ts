import { test, expect } from '@playwright/test';
import path from 'node:path';
import { appendFile, cp, mkdir } from 'node:fs/promises';
import { startDaemon } from './daemon';
const origin = 'http://127.0.0.1:43210';
const assets = path.resolve(__dirname, '../../crates/daemon/src');
for (const width of [1200, 390]) {
  test(`Running monitor clears exited processes and unavailable data at ${width}px`, async ({ page }) => {
    await page.setViewportSize({ width, height: 840 });
    let live = true;
    let unavailable = false;
    await page.route(`${origin}/**`, route => {
      const url = new URL(route.request().url());
      if (url.pathname === '/') return route.fulfill({ path: path.join(assets, 'app-ui.html') });
      if (url.pathname === '/app/app.js') return route.fulfill({ path: path.join(assets, 'app-ui.js') });
      if (url.pathname === '/app/app.css') return route.fulfill({ path: path.resolve(__dirname, '../app-ui/app.css') });
      if (url.pathname === '/api/v1/sessions') return route.fulfill({ json: { sessions: [{ id: 'monitor-chat', title: 'Monitor tests', agent: 'codex', repo_path: '/workspace/test', managed: true }] } });
      if (url.pathname === '/api/v1/command') {
        const request = route.request().postDataJSON();
        if (request.type === 'running') return route.fulfill({ json: unavailable ? { type: 'error', message: 'Inspection unavailable' } : {
          type: 'running', observed_at: '2026-12-06T10:01:00Z', chats: [{ session_id: 'monitor-chat', agent: 'codex',
            tasks_notice: 'Background task status unknown: this agent has no verified job lifecycle schema.',
            tasks: live ? [{ id: 'job', label: 'Run checks', state: 'running', elapsed_seconds: 60, trust: 'estimated' }] : [],
            processes: live ? [{ pid: 101, name: 'node', started_at: 123 }] : [],
            ports: live ? [{ pid: 101, address: '127.0.0.1:3000' }] : [], process_notice: null,
          }],
        } });
        return route.fulfill({ json: { type: request.type } });
      }
      return route.fulfill({ status: 404 });
    });
    await page.goto(origin);
    const running = page.getByRole('region', { name: 'Running', exact: true });
    await expect(running.getByText('Run checks')).toBeVisible();
    await expect(running.getByText('127.0.0.1:3000')).toBeVisible();
    await expect(running.getByText(/60 s.*estimated/)).toBeVisible();
    const monitorBox = await running.boundingBox();
    const composerBox = await page.locator('.composer-wrap').boundingBox();
    const contentBottom = await running.locator('li').last().evaluate(el => el.getBoundingClientRect().bottom);
    expect(contentBottom).toBeLessThanOrEqual(composerBox!.y);
    expect(monitorBox!.y + monitorBox!.height).toBeLessThanOrEqual(composerBox!.y);
    await running.getByRole('button', { name: 'Open chat' }).click();
    const chatMonitor = page.getByRole('group', { name: 'Running in this chat' });
    await chatMonitor.locator('summary').click();
    await expect(chatMonitor.getByText('node')).toBeVisible();
    live = false;
    await chatMonitor.getByRole('button', { name: 'Refresh' }).click();
    await expect(chatMonitor.getByText('node', { exact: true })).toHaveCount(0);
    await expect(chatMonitor.getByText(/No attributed processes/)).toBeVisible();
    unavailable = true;
    await chatMonitor.getByRole('button', { name: 'Refresh' }).click();
    await expect(chatMonitor.getByText(/Inspection unavailable/)).toBeVisible();
    await expect(chatMonitor.getByText('127.0.0.1:3000')).toHaveCount(0);
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBeTruthy();
    await page.unrouteAll({ behavior: 'ignoreErrors' });
  });
}


test('real daemon projects ingested background tasks without exposing results', async ({ page, request }) => {
  const id = '11111111-1111-4111-8111-111111111111';
  const daemon = await startDaemon({ noAgents: true, seedWith: async home => {
    const project = path.join(home, 'claude', 'projects', '-work-console-demo');
    await mkdir(project, { recursive: true });
    const log = path.join(project, `${id}.jsonl`);
    await cp(path.resolve(__dirname, '../../fixtures/claude-code/v2.1/session_sample.jsonl'), log);
    await appendFile(log, '\n' + JSON.stringify({ type: 'user', sessionId: id, uuid: 'monitor-completion', timestamp: new Date().toISOString(),
      message: { role: 'user', content: '<task-notification><task-id>checks</task-id><status>completed</status><summary>Run checks</summary><result>PRIVATE_OUTPUT_MUST_NOT_LEAVE_READER</result></task-notification>' } }) + '\n');
  } });
  try {
    const headers = { Authorization: `Bearer ${daemon.token}` };
    await expect.poll(async () => {
      const reply = await request.post(`${daemon.base}/api/v1/command`, { headers, data: { type: 'running', session_id: `claude-code:${id}` } });
      const data = await reply.json();
      expect(JSON.stringify(data)).not.toContain('PRIVATE_OUTPUT_MUST_NOT_LEAVE_READER');
      return data.chats?.[0]?.tasks?.[0]?.state;
    }, { timeout: 30000 }).toBe('completed');
    await page.goto(daemon.consoleUrl);
    await expect(page.getByRole('region', { name: 'Running', exact: true }).getByText('Run checks')).toBeVisible();
    await page.getByRole('region', { name: 'Running', exact: true }).getByRole('button', { name: 'Open chat' }).click();
    const monitor = page.getByRole('group', { name: 'Running in this chat' });
    await monitor.locator('summary').click();
    await expect(monitor.getByText(/completed/)).toBeVisible();
  } finally { await daemon.stop(); }
});
