import { test, expect } from '@playwright/test';
import path from 'node:path';
import { appendFile, cp, mkdir } from 'node:fs/promises';
import { startDaemon } from './daemon';
const origin = 'http://127.0.0.1:43210';
const assets = path.resolve(__dirname, '../../crates/daemon/src');
for (const width of [1200, 390]) {
  test(`Running monitor clears exited processes and unavailable data at ${width}px`, async ({ page }) => {
    await page.setViewportSize({ width, height: 840 });
    const live = true;
    const unavailable = false;
    await page.route(`${origin}/**`, route => {
      const url = new URL(route.request().url());
      if (url.pathname === '/') return route.fulfill({ path: path.join(assets, 'app-ui.html') });
      if (url.pathname === '/app/app.js') return route.fulfill({ path: path.join(assets, 'app-ui.js') });
      if (url.pathname === '/app/app.css') return route.fulfill({ path: path.resolve(__dirname, '../app-ui/app.css') });
      if (url.pathname === '/api/v1/sessions') return route.fulfill({ json: { sessions: [{ id: 'monitor-chat', title: 'Monitor tests', agent: 'codex', repo_path: '/workspace/test', managed: true }] } });
      if (url.pathname === '/api/v1/command') {
        const request = route.request().postDataJSON();
        if (request.type === 'setup') return route.fulfill({ json: { type: 'setup', blocker: 'permission', agent: 'Codex', busy: null } });
        if (request.type === 'media') return route.fulfill({ json: { type: 'media', status: { supported: true, players: [], now: { player: 'test', player_name: 'Music', title: 'A very long song title '.repeat(20), artist: 'A long artist name', playing: true } } } });
        if (request.type === 'running') return route.fulfill({ json: unavailable ? { type: 'error', message: 'Inspection unavailable' } : {
          type: 'running', observed_at: '2026-12-06T10:01:00Z', chats: [{ session_id: 'monitor-chat', agent: 'codex',
            tasks_notice: live ? null : 'No recent explicit background task records. Unreported jobs remain unknown.',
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
    const media = page.locator('.media');
    await expect(media).toBeVisible();
    const mediaBounds = await media.boundingBox();
    const nextBounds = await media.getByRole('button', { name: 'Next track', exact: true }).boundingBox();
    expect(nextBounds!.x + nextBounds!.width).toBeLessThanOrEqual(mediaBounds!.x + mediaBounds!.width + 1);
    await page.locator('.model-btn').click();
    await page.getByRole('menuitem', { name: 'Limits for every agent' }).click();
    await expect(page.getByRole('menu', { name: 'Agent', exact: true })).toBeHidden();
    await expect(page.getByRole('dialog', { name: 'Limits', exact: true })).toBeVisible();
    await page.keyboard.press('Escape');
    await page.evaluate(() => { location.hash = '/chat/monitor-chat'; });
    await expect(page.getByRole('alert').filter({ hasText: 'waiting for your permission' })).toBeVisible();
    await expect(page.getByRole('button', { name: 'Answer in terminal' })).toBeVisible();
    const pill = page.locator('.live-activity-pill');
    await expect(pill).toBeVisible();
    await pill.click();
    const dialog = page.getByRole('dialog', { name: 'Running activity' });
    await expect(dialog.getByText('Run checks')).toBeVisible();
    await expect(dialog.getByText(/101/)).toHaveCount(0);
    await page.keyboard.press('Escape');
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBeTruthy();
    await page.screenshot({ path: `test-results/home-media-${width}.png` });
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
    await page.locator('.chat-row').first().click();
    // Completed background tasks do not render a live activity pill.
    await expect(page.locator('.live-activity-pill')).toHaveCount(0);
  } finally { await daemon.stop(); }
});

for (const width of [1200, 390]) {
  test(`Running page shows containers and pods and stops only with confirmation at ${width}px`, async ({ page }) => {
    await page.setViewportSize({ width, height: 1300 });
    const requests: Record<string, unknown>[] = [];
    let stopped = false;
    await page.route(`${origin}/**`, route => {
      const url = new URL(route.request().url());
      if (url.pathname === '/') return route.fulfill({ path: path.join(assets, 'app-ui.html') });
      if (url.pathname === '/app/app.js') return route.fulfill({ path: path.join(assets, 'app-ui.js') });
      if (url.pathname === '/app/app.css') return route.fulfill({ path: path.resolve(__dirname, '../app-ui/app.css') });
      if (url.pathname === '/api/v1/sessions') return route.fulfill({ json: { sessions: [] } });
      if (url.pathname === '/api/v1/command') {
        const request = route.request().postDataJSON();
        requests.push(request);
        if (request.type === 'running_container_stop') { stopped = true; return route.fulfill({ json: { type: 'running_container_stop', id: request.id, name: 'shop-api-1' } }); }
        if (request.type === 'running') return route.fulfill({ json: {
          type: 'running', observed_at: '2026-12-18T02:00:00Z', chats: [], profile_id: 'default',
          docker: { available: true, trust: 'exact', containers: [
            ...(stopped ? [] : [{ id: 'b0e74ecf17b4', name: 'shop-api-1', image: 'ghcr.io/example/api:1.4.2', state: 'running', status: 'Up 37 minutes (healthy)', ports: ['0.0.0.0:8080->8080/tcp'], project: 'shop', age_seconds: 7200, stoppable: true, trust: 'exact' }]),
            { id: 'aa11bb22cc33', name: 'k8s_coredns_coredns', image: 'registry.k8s.io/coredns/coredns:v1.11.3', state: 'running', status: 'Up 8 days', ports: [], stoppable: false, trust: 'exact' },
            { id: 'cc44dd55ee66', name: 'old-db', image: 'postgres:16', state: 'running', status: 'Up 3 hours', ports: [], age_seconds: 287 * 3600 + 60, stoppable: false, trust: 'exact' },
          ] },
          kubernetes: { available: true, trust: 'exact', context: 'kind-dev', pods: [
            { name: 'worker-5f9b7c8d9-abcde', namespace: 'shop', phase: 'Running', ready_containers: 0, total_containers: 1, restarts: 12, status_text: 'CrashLoopBackOff', age_seconds: 3600, trust: 'exact' },
          ] },
        } });
        return route.fulfill({ json: { type: request.type } });
      }
      return route.fulfill({ status: 404 });
    });
    await page.goto(`${origin}/#/running`);
    const main = page.getByRole('main', { name: 'Running' });
    await expect(main.getByText('shop-api-1')).toBeVisible();
    await expect(main.getByText('Compose project shop')).toBeVisible();
    await expect(main.getByText('0.0.0.0:8080->8080/tcp')).toBeVisible();
    await expect(main.getByText('Created 2 hours ago')).toBeVisible();
    await expect(main.getByText('Started 1 hour ago')).toBeVisible();
    // A long-lived container reads in days, as created, next to Docker's own "Up 3 hours".
    await expect(main.getByText('Created 11 days ago')).toBeVisible();
    await expect(main.getByText(/287h/)).toHaveCount(0);
    await expect(main.getByText('CrashLoopBackOff')).toBeVisible();
    await expect(main.getByText('0/1 ready')).toBeVisible();
    await expect(main.getByText('Namespace shop')).toBeVisible();
    await expect(main.getByText(/Context kind-dev\./)).toBeVisible();
    // Only the project's container has Stop; system containers and pods have none.
    await expect(main.getByRole('button', { name: /^Stop / })).toHaveCount(1);
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBeTruthy();
    await page.screenshot({ path: `test-results/running-page-${width}.png` });
    await main.getByRole('button', { name: 'Stop shop-api-1' }).click();
    const confirm = page.getByRole('alertdialog', { name: 'Stop shop-api-1?' });
    await expect(confirm).toBeVisible();
    await confirm.getByRole('button', { name: 'Cancel' }).click();
    expect(requests.some(r => r.type === 'running_container_stop')).toBeFalsy();
    await main.getByRole('button', { name: 'Stop shop-api-1' }).click();
    await page.getByRole('alertdialog').getByRole('button', { name: 'Stop container' }).click();
    await expect(main.getByText('Stopped shop-api-1.')).toBeVisible();
    expect(requests.find(r => r.type === 'running_container_stop')).toMatchObject({ id: 'b0e74ecf17b4', engine: '' });
    await expect(main.getByRole('button', { name: /^Stop / })).toHaveCount(0);
    await page.unrouteAll({ behavior: 'ignoreErrors' });
  });

  test(`Running page shows each SSH machine's containers and pods and stops there with confirmation at ${width}px`, async ({ page }) => {
    await page.setViewportSize({ width, height: 1300 });
    const requests: Record<string, unknown>[] = [];
    await page.route(`${origin}/**`, route => {
      const url = new URL(route.request().url());
      if (url.pathname === '/') return route.fulfill({ path: path.join(assets, 'app-ui.html') });
      if (url.pathname === '/app/app.js') return route.fulfill({ path: path.join(assets, 'app-ui.js') });
      if (url.pathname === '/app/app.css') return route.fulfill({ path: path.resolve(__dirname, '../app-ui/app.css') });
      if (url.pathname === '/api/v1/sessions') return route.fulfill({ json: { sessions: [] } });
      if (url.pathname === '/api/v1/command') {
        const request = route.request().postDataJSON();
        requests.push(request);
        if (request.type === 'running_container_stop') return route.fulfill({ json: { type: 'running_container_stop', id: request.id, name: 'shop_web_1' } });
        if (request.type === 'running') return route.fulfill({ json: {
          type: 'running', observed_at: '2026-12-18T02:00:00Z', chats: [],
          docker: { available: true, trust: 'exact', containers: [] },
          kubernetes: { available: false, pods: [], trust: 'unknown', notice: 'kubectl is not installed on this computer, or Noyce cannot find it on the PATH.' },
          machines: [
            { id: 'vm', name: 'Lab VM',
              docker: { available: true, trust: 'exact', containers: [
                { id: '5e6f7a8b9c0d', name: 'shop_web_1', image: 'node:22', state: 'running', status: 'Up 2 minutes', ports: ['0.0.0.0:3000->3000/tcp'], project: 'shop', engine: 'ssh:vm', stoppable: true, trust: 'exact' },
                { id: '0a1b2c3d4e5f', name: 'by_hand', image: 'redis', state: 'running', status: 'Up 1 hour', ports: [], engine: 'ssh:vm', stoppable: false, trust: 'exact' },
              ] },
              kubernetes: { available: true, trust: 'exact', context: 'k3s-lab', pods: [
                { name: 'api-7c9d', namespace: 'shop', phase: 'Running', ready_containers: 1, total_containers: 1, restarts: 0, status_text: 'Running', trust: 'exact' },
              ] } },
            { id: 'new', name: 'New box', checking: true },
            { id: 'off', name: 'Old box',
              docker: { available: false, containers: [], trust: 'unknown', notice: 'Old box did not answer within 12 seconds. Check that the machine is on and your network or VPN works, then try again.' },
              kubernetes: { available: false, pods: [], trust: 'unknown', notice: 'Old box did not answer within 12 seconds. Check that the machine is on and your network or VPN works, then try again.' } },
          ],
        } });
        return route.fulfill({ json: { type: request.type } });
      }
      return route.fulfill({ status: 404 });
    });
    await page.goto(`${origin}/#/running`);
    const main = page.getByRole('main', { name: 'Running' });
    const vm = main.getByRole('region', { name: 'On Lab VM' });
    await expect(vm.getByText('shop_web_1')).toBeVisible();
    await expect(vm.getByText('Compose project shop')).toBeVisible();
    await expect(vm.getByText(/Context k3s-lab\./)).toBeVisible();
    await expect(vm.getByText('api-7c9d')).toBeVisible();
    // A machine that does not answer says so; it never reads as empty.
    const off = main.getByRole('region', { name: 'On Old box' });
    await expect(off.getByText('did not answer within 12 seconds').first()).toBeVisible();
    await expect(off.getByText('No running containers.')).toHaveCount(0);
    // A machine still being read says so instead of holding up the page or reading as empty.
    const fresh = main.getByRole('region', { name: 'On New box' });
    await expect(fresh.getByText('Still checking New box.', { exact: false })).toBeVisible();
    await expect(fresh.getByText('No running containers.')).toHaveCount(0);
    await expect(fresh.getByText('Not checked.')).toHaveCount(0);
    // Stop only for the project's container, after confirmation, sent to that machine.
    await expect(main.getByRole('button', { name: /^Stop / })).toHaveCount(1);
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBeTruthy();
    await vm.getByRole('button', { name: 'Stop shop_web_1' }).click();
    await page.getByRole('alertdialog', { name: 'Stop shop_web_1?' }).getByRole('button', { name: 'Stop container' }).click();
    await expect(main.getByText('Stopped shop_web_1.')).toBeVisible();
    expect(requests.find(r => r.type === 'running_container_stop')).toMatchObject({ id: '5e6f7a8b9c0d', engine: 'ssh:vm' });
    await page.unrouteAll({ behavior: 'ignoreErrors' });
  });

  test(`Running names each chat and dates a machine read from another day at ${width}px`, async ({ page }) => {
    await page.setViewportSize({ width, height: 840 });
    const yesterday = new Date(Date.now() - 26 * 3600 * 1000);
    await page.route(`${origin}/**`, route => {
      const url = new URL(route.request().url());
      if (url.pathname === '/') return route.fulfill({ path: path.join(assets, 'app-ui.html') });
      if (url.pathname === '/app/app.js') return route.fulfill({ path: path.join(assets, 'app-ui.js') });
      if (url.pathname === '/app/app.css') return route.fulfill({ path: path.resolve(__dirname, '../app-ui/app.css') });
      if (url.pathname === '/api/v1/sessions') return route.fulfill({ json: { sessions: [] } });
      if (url.pathname === '/api/v1/command') {
        const request = route.request().postDataJSON();
        const chat = (id: string, title: string | null) => ({ session_id: id, agent: 'codex', title, tasks_notice: null, process_notice: null, processes: [], ports: [],
          tasks: [{ id: `${id}-job`, label: 'npm run dev', state: 'running', elapsed_seconds: 180, trust: 'estimated' }] });
        if (request.type === 'running') return route.fulfill({ json: {
          type: 'running', observed_at: new Date().toISOString(),
          chats: [chat('a', 'Fix the login page'), chat('b', 'Upgrade the build'), chat('c', null)],
          docker: { available: true, trust: 'exact', containers: [] }, kubernetes: { available: true, trust: 'exact', pods: [] },
          machines: [{ id: 'vm', name: 'Lab VM', checked_at: yesterday.toISOString(), docker: { available: true, trust: 'exact', containers: [] }, kubernetes: { available: true, trust: 'exact', pods: [] } }],
        } });
        return route.fulfill({ json: { type: request.type } });
      }
      return route.fulfill({ status: 404 });
    });
    await page.goto(`${origin}/#/running`);
    const chats = page.getByRole('region', { name: 'Chats' });
    // Two chats with one agent read apart by their titles; the agent is named, never its id.
    await expect(chats.getByText('Fix the login page')).toBeVisible();
    await expect(chats.getByText('Upgrade the build')).toBeVisible();
    await expect(chats.getByText('Codex', { exact: true })).toHaveCount(3);
    await expect(chats.getByText('codex', { exact: true })).toHaveCount(0);
    // Each Open chat button names its chat, and a title cut short shows in full on hover.
    expect(await chats.getByRole('button', { name: /^Open chat/ }).evaluateAll((all) => all.map((b) => b.getAttribute('aria-label'))))
      .toEqual(['Open chat: Fix the login page', 'Open chat: Upgrade the build', 'Open chat: Codex']);
    await expect(chats.getByText('Fix the login page')).toHaveAttribute('title', 'Fix the login page');
    // An estimate leads with "about".
    await expect(chats.getByText('running, about 3m').first()).toBeVisible();
    // A read from yesterday carries its date, so it never passes for today's.
    const checked = page.getByRole('region', { name: 'On Lab VM' }).locator('time');
    await expect(checked).toHaveText(await page.evaluate((iso) => new Date(iso).toLocaleString([], { dateStyle: 'medium', timeStyle: 'short' }), yesterday.toISOString()));
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBeTruthy();
    await page.unrouteAll({ behavior: 'ignoreErrors' });
  });

  test(`Running page says Docker and kubectl are missing instead of showing zero at ${width}px`, async ({ page }) => {
    await page.setViewportSize({ width, height: 840 });
    await page.route(`${origin}/**`, route => {
      const url = new URL(route.request().url());
      if (url.pathname === '/') return route.fulfill({ path: path.join(assets, 'app-ui.html') });
      if (url.pathname === '/app/app.js') return route.fulfill({ path: path.join(assets, 'app-ui.js') });
      if (url.pathname === '/app/app.css') return route.fulfill({ path: path.resolve(__dirname, '../app-ui/app.css') });
      if (url.pathname === '/api/v1/sessions') return route.fulfill({ json: { sessions: [] } });
      if (url.pathname === '/api/v1/command') {
        const request = route.request().postDataJSON();
        if (request.type === 'running') return route.fulfill({ json: { type: 'running', observed_at: '2026-12-18T02:00:00Z', chats: [],
          docker: { available: false, containers: [], trust: 'unknown', notice: 'Docker is installed but not running. Start Docker Desktop or the Docker service, then refresh.' },
          kubernetes: { available: false, pods: [], trust: 'unknown', notice: 'kubectl is not installed on this computer, or Noyce cannot find it on the PATH.' } } });
        return route.fulfill({ json: { type: request.type } });
      }
      return route.fulfill({ status: 404 });
    });
    await page.goto(`${origin}/#/running`);
    const main = page.getByRole('main', { name: 'Running' });
    await expect(main.getByText('Docker is installed but not running.', { exact: false })).toBeVisible();
    await expect(main.getByText('kubectl is not installed', { exact: false })).toBeVisible();
    await expect(main.getByText(/\b0 (containers|pods)\b/)).toHaveCount(0);
    await page.unrouteAll({ behavior: 'ignoreErrors' });
  });

  test(`Running page keeps the last snapshot when a later read fails at ${width}px`, async ({ page }) => {
    await page.setViewportSize({ width, height: 840 });
    let reads = 0;
    await page.route(`${origin}/**`, route => {
      const url = new URL(route.request().url());
      if (url.pathname === '/') return route.fulfill({ path: path.join(assets, 'app-ui.html') });
      if (url.pathname === '/app/app.js') return route.fulfill({ path: path.join(assets, 'app-ui.js') });
      if (url.pathname === '/app/app.css') return route.fulfill({ path: path.resolve(__dirname, '../app-ui/app.css') });
      if (url.pathname === '/api/v1/sessions') return route.fulfill({ json: { sessions: [] } });
      if (url.pathname === '/api/v1/command') {
        const request = route.request().postDataJSON();
        if (request.type === 'running') {
          reads += 1;
          if (reads > 1) return route.fulfill({ json: { type: 'error', message: 'Running status unavailable. Refresh to retry.' } });
          return route.fulfill({ json: { type: 'running', observed_at: '2026-12-18T02:00:00Z', chats: [],
            docker: { available: true, trust: 'exact', containers: [{ id: 'b0e74ecf17b4', name: 'shop-api-1', image: 'api:1', state: 'running', status: 'Up 1 minute', ports: [], stoppable: false, trust: 'exact' }] },
            kubernetes: { available: false, pods: [], trust: 'unknown', notice: 'kubectl is not installed on this computer, or Noyce cannot find it on the PATH.' } } });
        }
        return route.fulfill({ json: { type: request.type } });
      }
      return route.fulfill({ status: 404 });
    });
    await page.goto(`${origin}/#/running`);
    const main = page.getByRole('main', { name: 'Running' });
    await expect(main.getByText('shop-api-1')).toBeVisible();
    await main.getByRole('button', { name: 'Refresh' }).click();
    // One failed read says so above what was last seen; it does not blank the page.
    await expect(main.getByText('Running status unavailable. Refresh to retry. Showing the last snapshot.')).toBeVisible();
    await expect(main.getByText('shop-api-1')).toBeVisible();
    await page.unrouteAll({ behavior: 'ignoreErrors' });
  });
}
