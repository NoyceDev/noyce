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
            tasks_notice: live ? null : 'No background tasks reported. A task the agent did not report is not shown.',
            tasks: live ? [{ id: 'job', label: 'Run checks', state: 'running', elapsed_seconds: 60, trust: 'estimated' }] : [],
            processes: live ? [{ pid: 101, name: 'node', started_at: 123 }] : [],
            ports: live ? [{ pid: 101, address: '127.0.0.1:3000' }] : [], process_notice: null,
          }],
        } });
        return route.fulfill({ json: { type: request.type } });
      }
      return route.fulfill({ status: 404 });
    });
    await page.goto(`${origin}/#/home`);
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

/** Serves the console with `reply` answering both Running reads, and records the requests. */
async function serveRunning(page: import('@playwright/test').Page, reply: (request: Record<string, unknown>) => unknown, requests: Record<string, unknown>[] = []) {
  await page.route(`${origin}/**`, async route => {
    const url = new URL(route.request().url());
    if (url.pathname === '/') return route.fulfill({ path: path.join(assets, 'app-ui.html') });
    if (url.pathname === '/app/app.js') return route.fulfill({ path: path.join(assets, 'app-ui.js') });
    if (url.pathname === '/app/app.css') return route.fulfill({ path: path.resolve(__dirname, '../app-ui/app.css') });
    if (url.pathname === '/api/v1/sessions') return route.fulfill({ json: { sessions: [] } });
    if (url.pathname === '/api/v1/command') {
      const request = route.request().postDataJSON();
      requests.push(request);
      const answer = await reply(request);
      if (answer) return route.fulfill({ json: answer });
      return route.fulfill({ json: { type: request.type } });
    }
    return route.fulfill({ status: 404 });
  });
}

const container = (over: Record<string, unknown>) => ({ state: 'running', status: 'Up 6 hours (healthy)', ports: [], age_seconds: 13 * 86400, stoppable: true, trust: 'exact', ...over });
/** Thirteen containers of one Compose project in WSL, as Supabase CLI starts them. */
const supabase = ['db', 'kong', 'auth', 'rest', 'realtime', 'storage', 'imgproxy', 'meta', 'studio', 'inbucket', 'analytics', 'vector', 'pooler'].map((name, i) => container({
  id: `5a${String(i).padStart(10, '0')}`, name: `supabase_${name}_shop`, image: `public.ecr.aws/supabase/${name}:1.0`, project: 'shop', engine: 'wsl:Ubuntu-22.04',
  ports: name === 'kong' ? ['0.0.0.0:54321->8000/tcp', '8443/tcp'] : name === 'db' ? ['0.0.0.0:54322->5432/tcp'] : ['4000/tcp'] }));
const demo = {
  type: 'running', observed_at: '2026-12-18T02:00:00Z',
  chats: [
    { session_id: 'web', agent: 'claude-code', title: 'Fix the login page', busy: true, place: 'computer', place_name: '', processes: [{ pid: 4100, name: 'node', started_at: 1 }], ports: [{ pid: 4100, address: '127.0.0.1:3000' }],
      process_notice: null, tasks_notice: 'Some background tasks may be missing: Noyce could not read this chat\'s whole log.',
      tasks: [{ id: 'dev', label: 'npm run dev', state: 'running', elapsed_seconds: 180, trust: 'estimated' },
        { id: 'sub', label: 'Agent "Review the PR" finished', state: 'completed', elapsed_seconds: null, trust: 'unknown' },
        { id: 'ci', label: 'Run the unit tests', state: 'failed', elapsed_seconds: 42, trust: 'exact' }] },
    { session_id: 'wsl', agent: 'codex', title: 'Upgrade the build', busy: false, place: 'wsl:Ubuntu-22.04', place_name: 'Ubuntu-22.04', processes: [], ports: [],
      process_notice: 'Processes in WSL are not shown from Windows. Run ps and ss -ltnp inside the distribution.', tasks_notice: null,
      tasks: [{ id: 'w', label: 'cargo test --workspace', state: 'running', elapsed_seconds: 65, trust: 'estimated' }] },
  ],
  docker: { available: true, trust: 'exact', containers: [...supabase,
    container({ id: 'aa11bb22cc33', name: 'k8s_coredns', image: 'registry.k8s.io/coredns:v1.11.3', status: 'Up 8 days', stoppable: false })] },
  kubernetes: { available: false, pods: [], trust: 'unknown', context: 'kind-dev',
    notice: 'The Kubernetes cluster in kubectl\'s current context did not answer. Start it or switch context, then refresh.' },
  machines: [
    { id: 'vm', name: 'Lab VM', checked_at: new Date().toISOString(),
      docker: { available: false, containers: [], trust: 'unknown', notice: 'Docker is running, but this account is not allowed to use it. On Linux, add your user to the docker group, then refresh.' },
      kubernetes: { available: false, pods: [], trust: 'unknown', notice: 'kubectl is not installed on that machine, or Noyce cannot find it on its PATH.' } },
  ],
};

for (const width of [1440, 390]) {
  test(`Running groups what runs by place, one line each, details on demand at ${width}px`, async ({ page }) => {
    await page.setViewportSize({ width, height: 1000 });
    await serveRunning(page, request => request.type === 'running' ? demo : null);
    await page.goto(`${origin}/#/running`);
    const main = page.getByRole('main', { name: 'Running' });
    const here = main.getByRole('region', { name: 'This computer' });
    const wsl = main.getByRole('region', { name: 'WSL: Ubuntu-22.04' });
    const vm = main.getByRole('region', { name: 'Lab VM' });
    await expect(here.getByText('Fix the login page')).toBeVisible();
    // One line per chat: what runs, its port and a failed job's count; finished work and notes wait in details.
    await expect(here.locator('.run-toggle').getByText('npm run dev')).toBeVisible();
    await expect(here.getByText(':3000', { exact: true })).toBeVisible();
    await expect(here.getByText('1 failed')).toBeVisible();
    await expect(main.getByText('Review the PR', { exact: false })).toBeHidden();
    await expect(main.getByText('could not read this chat', { exact: false })).toBeHidden();
    await expect(main.getByText('Processes in WSL', { exact: false })).toBeHidden();
    await expect(wsl.getByText('Upgrade the build')).toBeVisible();
    // Thirteen containers of one project are one row in their place, never thirteen.
    await expect(wsl.getByText('shop', { exact: true })).toBeVisible();
    await expect(wsl.locator('.run-toggle').getByText('13 containers')).toBeVisible();
    await expect(wsl.getByText('All healthy')).toBeVisible();
    await expect(wsl.locator('.op-tbl-row').getByText(':54321', { exact: true })).toBeVisible();
    await expect(main.getByText('supabase_db_shop')).toBeHidden();
    await expect(main.getByText('WSL: Ubuntu-22.04')).toHaveCount(1);
    await expect(main.getByText(/Created \d+ days ago/).first()).toBeHidden();
    // A system container stays listed but cannot be stopped.
    await expect(here.getByText('Other containers')).toBeVisible();
    await expect(main.getByRole('button', { name: /^Stop / })).toHaveCount(1);
    // kubectl's failure is never dumped, and a missing tool on the VM says nothing at all.
    await expect(main.getByText(/memcache|Kubernetes pods/)).toHaveCount(0);
    await expect(main.getByText('kubectl is not installed', { exact: false })).toHaveCount(0);
    await expect(vm.getByText('not allowed to use it', { exact: false })).toBeVisible();
    await expect(main.getByText('Not checked')).toBeVisible();
    await expect(main.getByText('did not answer', { exact: false })).toBeHidden();
    // No confidence badges.
    await expect(main.getByText(/^(EXACT|ESTIMATED|UNKNOWN|API)$/)).toHaveCount(0);
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBeTruthy();

    // Details open per row, by keyboard too.
    const toggle = here.getByRole('button', { name: /^Fix the login page/ });
    await expect(toggle).toHaveAttribute('aria-expanded', 'false');
    await toggle.focus();
    await page.keyboard.press('Enter');
    await expect(toggle).toHaveAttribute('aria-expanded', 'true');
    await expect(here.getByText('Agent "Review the PR" finished')).toBeVisible();
    await expect(here.getByText('running, about 3m')).toBeVisible();
    // Nothing is read again here, and the time still goes on.
    await expect(here.getByText(/^running, about 3m [2-9]s$/)).toBeVisible();
    await expect(here.getByText('127.0.0.1:3000')).toBeVisible();
    await expect(here.getByText('could not read this chat', { exact: false })).toBeVisible();
    await wsl.getByRole('button', { name: /^shop/ }).click();
    await expect(wsl.getByText('supabase_db_shop')).toBeVisible();
    await expect(wsl.getByRole('list', { name: 'Containers in shop' }).getByText(':54321', { exact: true })).toBeVisible();
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBeTruthy();
    // Each Open chat button names its chat.
    expect(await main.getByRole('button', { name: /^Open chat/ }).evaluateAll(all => all.map(b => b.getAttribute('aria-label'))))
      .toEqual(['Open chat: Fix the login page', 'Open chat: Upgrade the build']);
    await page.unrouteAll({ behavior: 'ignoreErrors' });
  });

  test(`Running stops a whole Compose project or one container only with confirmation at ${width}px`, async ({ page }) => {
    await page.setViewportSize({ width, height: 1000 });
    const requests: Record<string, unknown>[] = [];
    const stopped = new Set<string>();
    await serveRunning(page, request => {
      if (request.type === 'running_container_stop') { stopped.add(String(request.id)); return { type: 'running_container_stop', id: request.id, name: 'x' }; }
      if (request.type !== 'running') return null;
      return { type: 'running', chats: [], docker: { available: true, trust: 'exact', containers: [
        container({ id: 'b0e74ecf17b4', name: 'shop-api-1', image: 'api:1', project: 'shop', engine: '' }),
        container({ id: 'b0e74ecf17b5', name: 'shop-db-1', image: 'postgres:16', project: 'shop', engine: '' }),
        container({ id: '5e6f7a8b9c0d', name: 'lab_web_1', image: 'node:22', project: 'lab', engine: 'ssh:vm', state: 'restarting', status: 'Restarting (1) 4 seconds ago' }),
      ].filter(c => !stopped.has(String((c as Record<string, unknown>).id))) }, machines: [],
      kubernetes: { available: true, trust: 'exact', context: 'kind-dev', pods: [
        { name: 'worker-5f9b7c8d9-abcde', namespace: 'shop', phase: 'Running', ready_containers: 0, total_containers: 1, restarts: 12, status_text: 'CrashLoopBackOff', age_seconds: 3600, trust: 'exact' },
        // A job that ended well has no ready container, and nothing is wrong with it.
        { name: 'nightly-28', namespace: 'jobs', phase: 'Succeeded', ready_containers: 0, total_containers: 1, restarts: 0, status_text: 'Completed', trust: 'exact' },
        { name: 'api-7c9d', namespace: 'shop', phase: 'Running', ready_containers: 1, total_containers: 1, restarts: 0, status_text: 'Running', trust: 'exact' }] } };
    }, requests);
    await page.goto(`${origin}/#/running`);
    const main = page.getByRole('main', { name: 'Running' });
    // Pods read as one line per namespace, and are never stopped from here.
    await expect(main.getByText('Pods in shop')).toBeVisible();
    await expect(main.getByText('1 not ready')).toHaveCount(1);
    await expect(main.getByText('Finished').first()).toBeVisible();
    await expect(main.getByText('Restarting', { exact: true }).first()).toBeVisible();
    await expect(main.getByRole('button', { name: /^Stop / })).toHaveCount(2);
    await main.getByRole('button', { name: 'Stop project shop' }).click();
    const confirm = page.getByRole('alertdialog', { name: 'Stop project shop?' });
    await confirm.getByRole('button', { name: 'Cancel' }).click();
    expect(requests.some(r => r.type === 'running_container_stop')).toBeFalsy();
    await main.getByRole('button', { name: 'Stop project shop' }).click();
    await page.getByRole('alertdialog').getByRole('button', { name: 'Stop project' }).click();
    await expect(main.getByText('Stopped shop.')).toBeVisible();
    expect(requests.filter(r => r.type === 'running_container_stop').map(r => [r.id, r.engine])).toEqual([['b0e74ecf17b4', ''], ['b0e74ecf17b5', '']]);
    await expect(main.getByText('shop', { exact: true })).toHaveCount(0);
    await page.unrouteAll({ behavior: 'ignoreErrors' });
  });
}

test('Running shows chats before the containers read answers', async ({ page }) => {
  let release = () => {};
  const slow = new Promise<void>(resolve => { release = resolve; });
  await serveRunning(page, async request => {
    if (request.type !== 'running') return null;
    if (request.chats === false) { await slow; return demo; }
    return { ...demo, docker: undefined, kubernetes: undefined, machines: undefined };
  });
  await page.goto(`${origin}/#/running`);
  const main = page.getByRole('main', { name: 'Running' });
  await expect(main.getByText('Fix the login page')).toBeVisible();
  await expect(main.getByText('Checking containers...')).toBeVisible();
  await expect(main.locator('.run-toggle').getByText('13 containers')).toHaveCount(0);
  release();
  await expect(main.locator('.run-toggle').getByText('13 containers')).toBeVisible();
  await expect(main.getByText('Checking containers...')).toHaveCount(0);
  await page.unrouteAll({ behavior: 'ignoreErrors' });
});

test('Running has its own sidebar icon, not the title bar activity glyph', async ({ page }) => {
  await serveRunning(page, request => request.type === 'running' ? { type: 'running', chats: [], machines: [] } : null);
  await page.goto(`${origin}/#/running`);
  const nav = page.getByRole('button', { name: 'Running', exact: true }).locator('svg path');
  const activity = page.getByTestId('activity-toggle').locator('svg path');
  await expect(nav).toHaveCount(1);
  expect(await nav.getAttribute('d')).not.toEqual(await activity.first().getAttribute('d'));
  // No two sidebar destinations share one icon.
  const icons = await page.locator('.nav-row svg path').evaluateAll(all => all.map(p => p.getAttribute('d')));
  expect(new Set(icons).size).toBe(icons.length);
  await page.unrouteAll({ behavior: 'ignoreErrors' });
});

for (const width of [1200, 390]) {
  test(`Running says nothing is running instead of showing zero, and dates a machine read from another day at ${width}px`, async ({ page }) => {
    await page.setViewportSize({ width, height: 840 });
    const yesterday = new Date(Date.now() - 26 * 3600 * 1000);
    let machine = false;
    await serveRunning(page, request => request.type !== 'running' ? null : { type: 'running', chats: [],
      docker: { available: false, containers: [], trust: 'unknown', notice: 'Neither Docker nor Podman is installed on this computer, or Noyce cannot find them on the PATH.' },
      kubernetes: { available: false, pods: [], trust: 'unknown', notice: 'kubectl is not installed on this computer, or Noyce cannot find it on the PATH.' },
      machines: machine ? [{ id: 'vm', name: 'Lab VM', checked_at: yesterday.toISOString(), docker: { available: true, trust: 'exact', containers: [container({ id: 'c1', name: 'web', image: 'node', project: 'lab', engine: 'ssh:vm' })] }, kubernetes: { available: false, pods: [], trust: 'unknown' } },
        { id: 'new', name: 'New box', checking: true }] : [] });
    await page.goto(`${origin}/#/running`);
    const main = page.getByRole('main', { name: 'Running' });
    await expect(main.getByText('Nothing is running')).toBeVisible();
    await expect(main.getByText(/\b0 (containers|pods)\b/)).toHaveCount(0);
    await expect(main.getByRole('heading', { level: 2 })).toHaveCount(0);
    // Docker's absence is said, quietly, not as an empty section.
    await main.getByText('Not checked').click();
    await expect(main.getByText('Neither Docker nor Podman', { exact: false })).toBeVisible();
    machine = true;
    await main.getByRole('button', { name: 'Refresh' }).click();
    const vm = main.getByRole('region', { name: /Lab VM/ });
    await expect(vm.locator('time')).toHaveText(await page.evaluate(iso => new Date(iso).toLocaleString([], { dateStyle: 'medium', timeStyle: 'short' }), yesterday.toISOString()));
    // A machine still being read says so instead of reading as empty.
    await expect(main.getByRole('region', { name: 'New box' }).getByText('Checking New box...')).toBeVisible();
    await expect(main.getByText('Nothing is running')).toHaveCount(0);
    await page.unrouteAll({ behavior: 'ignoreErrors' });
  });

  test(`Running keeps the last snapshot when a later read fails at ${width}px`, async ({ page }) => {
    await page.setViewportSize({ width, height: 840 });
    let reads = 0;
    await serveRunning(page, request => {
      if (request.type !== 'running') return null;
      reads += 1;
      if (reads > 2) return { type: 'error', message: 'Running status unavailable. Refresh to retry.' };
      return { type: 'running', chats: [], docker: { available: true, trust: 'exact', containers: [container({ id: 'b0e74ecf17b4', name: 'shop-api-1', image: 'api:1', status: 'Up 1 minute', stoppable: false })] },
        kubernetes: { available: false, pods: [], trust: 'unknown' }, machines: [] };
    });
    await page.goto(`${origin}/#/running`);
    const main = page.getByRole('main', { name: 'Running' });
    await expect(main.getByText('Other containers')).toBeVisible();
    await main.getByRole('button', { name: 'Refresh' }).click();
    // One failed read says so above what was last seen; it does not blank the page.
    await expect(main.getByText('Running status unavailable. Refresh to retry. Showing the last snapshot.')).toBeVisible();
    await expect(main.getByText('Other containers')).toBeVisible();
    await page.unrouteAll({ behavior: 'ignoreErrors' });
  });
}
