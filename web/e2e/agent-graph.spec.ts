import path from 'node:path';
import type { Page } from '@playwright/test';
import { test, expect } from './fixtures';

// Agent graph: Overview > Agent graph opens a `graph:<chat>` pane built from the daemon's
// `agent_graph` command. These tests answer the command themselves with a handoff, a subagent,
// a waiting permission and folded turns, so the pane's wording, keyboard and actions are checked
// without a long seeded history. The daemon side is covered by crates/daemon/src/agent_graph_tests.rs.

test.beforeEach(async ({ page }) => {
  await page.route('**/app/app.js', (route) => route.fulfill({ path: path.resolve(__dirname, '../../crates/daemon/src/app-ui.js'), contentType: 'text/javascript' }));
  await page.route('**/app/app.css', (route) => route.fulfill({ path: path.resolve(__dirname, '../app-ui/app.css'), contentType: 'text/css' }));
});

const node = (id: string, kind: string, rank: number, parent: string | undefined, over: Record<string, unknown> = {}) =>
  ({ id, kind, rank, parent, title: id, subtitle: '', status: 'done', ...over });

function graph(expanded: boolean) {
  const nodes = [
    node('task', 'task', 0, undefined, { title: 'Your request', input: 'Add saved addresses to checkout.' }),
    node('chat', 'chat', 1, 'task', { title: 'Build the checkout flow', started_at: '2026-12-02T11:00:00Z', status: 'needs_you', links: [{ kind: 'open_chat', label: 'Open chat', target: 'x' }] }),
    node('s1', 'session', 2, 'chat', {
      title: 'Claude Code · claude-opus-4-5',
      agent: 'claude-code',
      session_id: 'cc-1', changes: [['2026-12-04T14:01:00Z', 'Model observed · A → B']],
      stats: { turns: 2, tools: 3, skills: 1, mcp: 0, files_changed: 1, duration_ms: 120000, cost_usd: 0.25, cost_trust: 'estimated', error_count: 0 },
    }),
    node('worker', 'worker', 2, 'chat', { title: 'Check keyboard navigation', status: 'done' }),
    node('sub', 'subagent', 3, 's1', { title: 'Write picker keyboard tests', status: 'working', session_id: 'sub-1' }),
    ...(expanded
      ? [node('sub2', 'subagent', 3, 's1', { title: 'Extra subagent', status: 'done', session_id: 'sub-2' })]
      : [node('more', 'more', 3, 's1', { title: '1 more subagent', expand: { key: 'subagents:s1', hidden: 1, shown: 5 } })]),
    node('s2', 'session', 2, 'chat', {
      title: 'Codex · gpt-5-codex',
      agent: 'codex',
      status: 'needs_you',
      session_id: 'cx-1',
      stats: { turns: 1, tools: 2, skills: 0, mcp: 0, files_changed: 1, duration_ms: 60000, cost_trust: 'unknown', error_count: 1 },
    }),
    node('perm', 'permission', 3, 's2', { title: 'Permission: shell', status: 'needs_you', approval_id: 'ap-1', input: 'npm run e2e', links: [{ kind: 'approve', label: 'Approve or deny', target: 'ap-1' }] }),
    node('res', 'result', 3, 's2', { title: 'PR #7', subtitle: 'https://github.com/acme/repo/pull/7', status: 'done' }),
  ];
  const edges = nodes.filter((n) => n.parent).map((n) => ({ from: n.parent, to: n.id, kind: n.kind === 'permission' ? 'waiting' : n.kind === 'subagent' || n.kind === 'more' ? 'spawned' : 'flow' }))
    .filter((e) => e.to !== 's2');
  edges.push({ from: 's1', to: 's2', kind: 'handoff', at: '2026-12-04T14:02:00Z', reason: 'limit reached' } as never);
  return { type: 'agent_graph', scope: 'chat', revision: expanded ? 'r2' : 'r1', nodes, edges, counts: {}, truncated: false, more_chats: 0, expand_step: 40 };
}

function sessionDetail(sessionId: string) {
  return {
    type: 'agent_graph_session',
    session_id: sessionId,
    agent: sessionId.startsWith('cx') ? 'codex' : 'claude-code',
    hidden_turns: 0,
    turns: [
      {
        id: 't1',
        title: 'Turn 1',
        status: sessionId.startsWith('cx') ? 'error' : 'done',
        prompt: 'Run the checkout picker tests',
        reply: sessionId.startsWith('cx') ? undefined : 'All picker tests pass.',
        error: sessionId.startsWith('cx') ? 'npm test failed: 1 failing' : undefined,
        steps: [
          {
            id: 'st1',
            kind: 'tool',
            title: 'shell',
            subtitle: 'npm test -- checkout',
            status: sessionId.startsWith('cx') ? 'error' : 'done',
            input: 'npm test -- checkout',
            output: sessionId.startsWith('cx') ? 'npm test failed: 1 failing' : undefined,
            edits_files: false,
          },
        ],
      },
    ],
  };
}

async function answerGraph(page: Page) {
  const seen: Record<string, unknown>[] = [];
  const decisions: Record<string, unknown>[] = [];
  // The console decides a permission over its own approvals endpoint, not the command channel.
  await page.route(/\/api\/v1\/approvals\/([^/]+)\/decision$/, async (route) => {
    const id = decodeURIComponent(new URL(route.request().url()).pathname.split('/').at(-2) || '');
    decisions.push({ id, ...(route.request().postDataJSON() as Record<string, unknown>) });
    await route.fulfill({ json: { ok: true } });
  });
  await page.route('**/api/v1/command', async (route) => {
    const body = route.request().postDataJSON() as Record<string, unknown>;
    if (body?.type === 'agent_graph_session') {
      seen.push(body);
      return route.fulfill({ json: sessionDetail(String(body.session_id || '')) });
    }
    if (body?.type !== 'agent_graph') return route.continue();
    seen.push(body);
    const expanded = Boolean(body.expand && (body.expand as Record<string, number>)['subagents:s1']);
    if (body.revision === (expanded ? 'r2' : 'r1')) return route.fulfill({ json: { type: 'agent_graph', unchanged: true, revision: body.revision } });
    await route.fulfill({ json: graph(expanded) });
  });
  return { seen, decisions };
}

async function openGraph(page: Page) {
  await page.locator('.chat-row').first().click();
  await page.getByRole('button', { name: /^Agent graph/ }).click();
  const pane = page.locator('[data-pane^="graph:"]');
  await expect(pane).toBeVisible();
  return pane;
}

test('the graph shows the handoff, rolled-up session stats, a subagent, a result and a permission', async ({ page, openApp }) => {
  const { seen } = await answerGraph(page);
  await openApp();
  const pane = await openGraph(page);
  expect(seen[0]).toMatchObject({ type: 'agent_graph' });
  await expect(pane.getByText('Switched at', { exact: false })).toContainText('limit reached');
  await expect(pane.locator('.ag-node[data-kind="permission"]')).toContainText('Needs you');
  await expect(pane.locator('.ag-node[data-kind="session"]').first()).toContainText('2 turns · 3 tools · 1 skill');
  await expect(pane.locator('.ag-node[data-kind="session"]').nth(1)).toContainText('1 error');
  await expect(pane.locator('.ag-node[data-kind="result"]')).toContainText('PR #7');
  await expect(pane.locator('.ag-node[data-kind="subagent"] .ag-pulse')).toBeVisible();
  await expect(pane.locator('.ag-summary')).toHaveText('1 needs you · 1 error · 1 working');
});

test('the handoff label fits between graph cards without covering the controls', async ({ page, openApp }) => {
  await answerGraph(page);
  await openApp();
  const pane = await openGraph(page);
  await pane.getByRole('button', { name: 'Fit', exact: true }).click();
  const label = pane.locator('.ag-edge-label');
  await expect(label).toBeVisible();
  const day = await page.evaluate(() => new Date('2026-12-04T14:02:00Z').toLocaleDateString([], { weekday: 'short' }));
  await expect(label).toContainText(day);
  const overlaps = await label.evaluate((el) => {
    const labelBox = el.getBoundingClientRect();
    return Array.from(el.parentElement!.querySelectorAll('.ag-node, .ag-collapse')).some((node) => {
      const box = node.getBoundingClientRect();
      return labelBox.left < box.right && labelBox.right > box.left &&
        labelBox.top < box.bottom && labelBox.bottom > box.top;
    });
  });
  expect(overlaps).toBe(false);
});

test('clicking a session opens the side panel with turns and steps', async ({ page, openApp }) => {
  const { seen } = await answerGraph(page);
  await openApp();
  const pane = await openGraph(page);
  await pane.getByRole('button', { name: 'Fit', exact: true }).click();
  await pane.locator('.ag-node[data-kind="session"]').first().click();
  const details = pane.getByRole('complementary', { name: /Details: Claude Code/ });
  await expect(details).toBeVisible();
  await expect(details.getByText('Run the checkout picker tests').first()).toBeVisible();
  await details.getByRole('button', { name: /shell/ }).click();
  await expect(details.getByText('npm test -- checkout').nth(1)).toBeVisible();
  expect(seen.some((req) => req.type === 'agent_graph_session' && req.session_id === 'cc-1')).toBe(true);
});

test('a permission is approved from its details', async ({ page, openApp }) => {
  const { decisions } = await answerGraph(page);
  await openApp();
  const pane = await openGraph(page);
  await pane.locator('.ag-node[data-kind="permission"]').click();
  const details = pane.getByRole('complementary', { name: /Details: Permission: shell/ });
  await expect(details.getByText('npm run e2e')).toBeVisible();
  await details.getByRole('button', { name: 'Approve' }).click();
  await expect.poll(() => decisions.length).toBe(1);
  expect(decisions[0]).toMatchObject({ id: 'ap-1', decision: 'allow', scope: 'once' });
});

test('arrow keys move between cards and Enter opens details', async ({ page, openApp }) => {
  await answerGraph(page);
  await openApp();
  const pane = await openGraph(page);
  const canvas = pane.locator('.ag-canvas');
  await canvas.focus();
  await page.keyboard.press('Home');
  await page.keyboard.press('ArrowRight');
  await page.keyboard.press('Enter');
  await expect(pane.getByRole('complementary', { name: 'Details: Build the checkout flow' })).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(pane.getByRole('complementary')).toHaveCount(0);
});

test('Show more subagents asks for more and shows them', async ({ page, openApp }) => {
  const { seen } = await answerGraph(page);
  await openApp();
  const pane = await openGraph(page);
  await pane.getByRole('button', { name: 'Fit', exact: true }).click();
  await pane.locator('.ag-node[data-kind=subagent]').click();
  await pane.getByRole('button', { name: 'Fit', exact: true }).click();
  await pane.getByRole('button', { name: 'Show 1 more subagent' }).click();
  await expect(pane.locator('.ag-node', { hasText: 'Extra subagent' })).toBeVisible();
  expect(seen.at(-1)).toMatchObject({ expand: { 'subagents:s1': 6 } });
});

test('a narrow window shows the graph as a list with the same statuses', async ({ page, openApp }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await answerGraph(page);
  await openApp();
  await page.locator('.chat-row:visible').first().click();
  await page.getByRole('button', { name: 'Show overview' }).click();
  await page.getByRole('button', { name: /^Agent graph/ }).click();
  const tree = page.getByRole('tree', { name: /Agent graph/ });
  await expect(tree).toBeVisible();
  await expect(tree.getByRole('treeitem').filter({ hasText: 'Permission: shell' })).toContainText('Needs you');
});

test('branch filters are independent and recorded changes open in details', async ({ page, openApp }) => {
  await answerGraph(page);
  await openApp();
  const pane = await openGraph(page);
  await expect(pane.locator('.ag-node[data-kind=subagent]')).toContainText('2 subagents');
  await pane.getByRole('combobox', { name: 'Subagents' }).click();
  await page.getByRole('option', { name: 'Hidden' }).click();
  await expect(pane.locator('.ag-node[data-kind=subagent]')).toHaveCount(0);
  await expect(pane.getByRole('combobox', { name: 'Workers' })).toHaveText('Grouped');
  await expect(pane.locator('.ag-node[data-kind=worker]')).toContainText('1 worker');
  await pane.getByRole('combobox', { name: 'Workers' }).click();
  await page.getByRole('option', { name: 'Expanded' }).click();
  await expect(pane.locator('.ag-node[data-kind=worker]')).toContainText('Check keyboard navigation');
  await expect(pane.locator('.ag-node[data-kind=subagent]')).toHaveCount(0);
  await pane.getByRole('button', { name: 'Fit', exact: true }).click();
  await pane.locator('.ag-node .ag-history').first().click();
  await expect(pane.getByLabel('Change history')).toContainText('Model observed · A → B');
});
