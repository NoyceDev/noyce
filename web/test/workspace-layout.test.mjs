import assert from 'node:assert/strict';
import { test } from 'node:test';
import { defaultLayout, readLayout, dockOverview } from '../app-ui/ui/workspace-layout.ts';

test('old, malformed and duplicate-pane layouts recover to the default', () => {
  for (const value of ['', '{}', '{"version":0}', '{"version":1,"tree":{"axis":"column","first":"chat","second":"chat","ratio":0.5}}']) {
    assert.deepEqual(readLayout(value), defaultLayout);
  }
});

test('all dock directions round-trip with a bounded split ratio', () => {
  for (const edge of ['left', 'right', 'top', 'bottom']) {
    const layout = dockOverview(edge, 2);
    assert.deepEqual(readLayout(JSON.stringify(layout)), layout);
    assert.equal(layout.tree.ratio, 0.75);
    assert.equal(layout.tree.first, ['left', 'top'].includes(edge) ? 'overview' : 'chat');
    assert.equal(layout.tree.axis, ['left', 'right'].includes(edge) ? 'row' : 'column');
  }
});

test('named presets retain valid layouts and skip malformed entries', async () => {
  const { readNamedLayouts } = await import('../app-ui/ui/workspace-layout.ts');
  const layout = dockOverview('bottom', 0.42);
  assert.deepEqual(readNamedLayouts(JSON.stringify([
    { name: '  Review  ', layout },
    { name: 'Review', layout: defaultLayout },
    { name: '', layout },
    { name: 'Broken', layout: {} },
  ])), [{ name: 'Review', layout }]);
  assert.deepEqual(readNamedLayouts('invalid'), []);
});

test('tool tabs retain their order and can move by either direction', async () => {
  const { readToolOrder, moveTool } = await import('../app-ui/ui/workspace-layout.ts');
  const order = readToolOrder(['terminal', 'file', 'file', 'unknown']);
  assert.deepEqual(order, ['terminal', 'file', 'diff']);
  assert.deepEqual(moveTool(order, 'diff', 'terminal'), ['diff', 'terminal', 'file']);
  assert.deepEqual(moveTool(order, 'terminal', 'diff'), ['file', 'diff', 'terminal']);
  assert.deepEqual(readToolOrder(null), ['file', 'diff', 'terminal']);
});

test('workspace presets save tool placement and migrate Overview-only entries', async () => {
  const { readNamedLayouts } = await import('../app-ui/ui/workspace-layout.ts');
  const tools = { dock: 'bottom', split: true, order: ['diff', 'terminal', 'file'] };
  const mixed = { ...dockOverview('top', 0.35), version: 2, tools };
  assert.deepEqual(readLayout(JSON.stringify(mixed)).tools, tools);
  assert.deepEqual(readNamedLayouts(JSON.stringify([{ name: 'Review', layout: mixed }]))[0].layout.tools, tools);
  const old = { version: 1, tree: mixed.tree };
  assert.deepEqual(readLayout(JSON.stringify(old)).tree, mixed.tree);
  assert.equal(readLayout(JSON.stringify(old)).tools, undefined);
});

test('moving a tool into a nested split persists and grouping collapses the empty split', async () => {
  const { movePane } = await import('../app-ui/ui/workspace-layout.ts');
  const layout = movePane(defaultLayout, 'terminal', 'overview', 'bottom');
  assert.equal(layout.splitTree.axis, 'row');
  assert.equal(layout.splitTree.second.axis, 'column');
  assert.deepEqual(layout.splitTree.second.first.tabs, ['overview']);
  assert.deepEqual(layout.splitTree.second.second.tabs, ['terminal']);
  assert.deepEqual(readLayout(JSON.stringify(layout)), layout);
  const grouped = movePane(layout, 'terminal', 'overview', 'tab');
  assert.deepEqual(grouped.splitTree.second.tabs, ['overview', 'terminal']);
});
