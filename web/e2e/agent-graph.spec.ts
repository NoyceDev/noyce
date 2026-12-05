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
    node('chat', 'chat', 1, 'task', { title: 'Build the checkout flow', status: 'needs_you', links: [{ kind: 'open_chat', label: 'Open chat', target: 'x' }] }),
    node('s1', 'session', 2, 'chat', { title: 'Claude Code · claude-opus-4-5', agent: 'claude-code' }),
    ...(expanded ? [node('t0', 'turn', 3, 's1', { title: 'Turn 1', subtitle: 'An older turn' })]
      : [node('more', 'more', 3, 's1', { title: '1 earlier turn', expand: { key: 's1', hidden: 1, shown: 1 } })]),
    node('t1', 'turn', 3, 's1', { title: 'Turn 2', subtitle: 'Make the picker keyboard friendly' }),
    node('sub', 'subagent', 4, 't1', { title: 'Write picker keyboard tests', status: 'working' }),
    node('s2', 'session', 2, 'chat', { title: 'Codex · gpt-5-codex', agent: 'codex', status: 'needs_you' }),
    node('t2', 'turn', 3, 's2', { title: 'Turn 1', status: 'needs_you' }),
    node('bash', 'tool', 4, 't2', { title: 'shell', status: 'error', input: 'npm test -- checkout', output: 'npm test failed: 1 failing' }),
    node('perm', 'permission', 4, 't2', { title: 'Permission: shell', status: 'needs_you', approval_id: 'ap-1', input: 'npm run e2e', links: [{ kind: 'approve', label: 'Approve or deny', target: 'ap-1' }] }),
  ];
  const edges = nodes.filter((n) => n.parent).map((n) => ({ from: n.parent, to: n.id, kind: n.kind === 'permission' ? 'waiting' : n.kind === 'subagent' ? 'spawned' : 'flow' }))
    .filter((e) => e.to !== 's2');
  edges.push({ from: 's1', to: 's2', kind: 'handoff', at: '2026-12-04T14:02:00Z', reason: 'limit reached' } as never);
  return { type: 'agent_graph', scope: 'chat', revision: expanded ? 'r2' : 'r1', nodes, edges, counts: {}, truncated: false, more_chats: 0, expand_step: 40 };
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
    if (body?.type !== 'agent_graph') return route.continue();
    seen.push(body);
    const expanded = Boolean(body.expand && (body.expand as Record<string, number>).s1);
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

test('the graph shows the handoff, a subagent, an error and a permission in plain words', async ({ page, openApp }) => {
  const { seen } = await answerGraph(page);
  await openApp();
  const pane = await openGraph(page);
  expect(seen[0]).toMatchObject({ type: 'agent_graph' });
  await expect(pane.getByText('Switched at', { exact: false })).toContainText('limit reached');
  await expect(pane.locator('.ag-node[data-kind="permission"]')).toContainText('Needs you');
  await expect(pane.locator('.ag-node[data-kind="tool"]')).toContainText('Error');
  await expect(pane.locator('.ag-node[data-kind="subagent"] .ag-pulse')).toBeVisible();
  await expect(pane.locator('.ag-summary')).toHaveText('1 needs you · 1 error');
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

test('Show earlier turns asks for more and shows them', async ({ page, openApp }) => {
  const { seen } = await answerGraph(page);
  await openApp();
  const pane = await openGraph(page);
  // The graph opens zoomed on the card that needs you; Fit brings the folded turns into view.
  await pane.getByRole('button', { name: 'Fit', exact: true }).click();
  await pane.getByRole('button', { name: 'Show 1 earlier turn' }).click();
  await expect(pane.locator('.ag-node', { hasText: 'An older turn' })).toBeVisible();
  expect(seen.at(-1)).toMatchObject({ expand: { s1: 2 } });
});

test('a narrow window shows the graph as a list with the same statuses', async ({ page, openApp }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await answerGraph(page);
  await openApp();
  await page.getByRole('button', { name: 'Show sidebar' }).click();
  await page.locator('.chat-row:visible').first().click();
  await page.getByRole('button', { name: 'Show overview' }).click();
  await page.getByRole('button', { name: /^Agent graph/ }).click();
  const tree = page.getByRole('tree', { name: /Agent graph/ });
  await expect(tree).toBeVisible();
  await expect(tree.getByRole('treeitem').filter({ hasText: 'Permission: shell' })).toContainText('Needs you');
});
