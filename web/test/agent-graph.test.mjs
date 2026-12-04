import test from 'node:test';
import assert from 'node:assert/strict';
import {
  CARD_H, CARD_W, COL_GAP, edgePath, expandAfter, fitTransform, focusNode, handoffLabel, initialView, layoutGraph, moreLabel, navigate,
  parseGraph, revealTransform, summaryLine, treeRows, treeTrunk, viewRect, visibleEdges, visibleIds, zoomAt,
} from '../app-ui/ui/agent-graph.ts';

const n = (id, kind, rank, parent, over = {}) => ({ id, kind, rank, parent, title: id, subtitle: '', status: 'done', ...over });

/** Task -> chat -> two sessions (handoff) -> turns -> steps, plus a permission and a subagent. */
function sample() {
  return parseGraph({
    scope: 'chat', revision: 'r1', expand_step: 40, truncated: false, more_chats: 0, counts: {},
    nodes: [
      n('task', 'task', 0),
      n('chat', 'chat', 1, 'task', { status: 'needs_you' }),
      n('s1', 'session', 2, 'chat', { agent: 'claude-code' }),
      n('t1', 'turn', 3, 's1'),
      n('a', 'tool', 4, 't1'),
      n('b', 'tool', 4, 't1', { status: 'error' }),
      n('sub', 'subagent', 4, 't1', { status: 'working' }),
      n('sub-step', 'tool', 5, 'sub'),
      n('s2', 'session', 2, 'chat', { agent: 'codex', status: 'needs_you' }),
      n('more', 'more', 3, 's2', { title: '40 earlier turns', expand: { key: 's2', hidden: 52, shown: 12 } }),
      n('t2', 'turn', 3, 's2', { status: 'needs_you' }),
      n('c', 'tool', 4, 't2', { status: 'working' }),
      n('perm', 'permission', 4, 't2', { status: 'needs_you', approval_id: 'ap1' }),
      { id: 'bad', kind: 'nonsense', rank: 1 },
      { id: 'chat', kind: 'chat', rank: 1 },
    ],
    edges: [
      { from: 'task', to: 'chat', kind: 'flow' },
      { from: 'chat', to: 's1', kind: 'flow' },
      { from: 's1', to: 's2', kind: 'handoff', at: '2026-12-04T14:02:00Z', reason: 'limit reached' },
      { from: 't2', to: 'perm', kind: 'waiting' },
      { from: 't1', to: 'sub', kind: 'spawned' },
      { from: 'ghost', to: 'chat', kind: 'flow' },
      { from: 'chat', to: 's1', kind: 'teleport' },
    ],
  });
}

test('parsing drops malformed nodes, repeated ids and edges to nowhere', () => {
  const g = sample();
  assert.equal(g.nodes.length, 13);
  assert.ok(!g.nodes.some((node) => node.id === 'bad'));
  assert.equal(g.edges.length, 5);
  assert.equal(g.revision, 'r1');
  assert.equal(parseGraph({}).nodes.length, 0);
});

test('layout puts each kind in its column and a parent level with its children', () => {
  const g = sample();
  const layout = layoutGraph(g);
  const r = (id) => layout.rects.get(id);
  assert.equal(r('chat').x - r('task').x, CARD_W + COL_GAP);
  assert.equal(r('s1').x, r('s2').x, 'sessions share a column');
  assert.equal(r('a').x, r('perm').x, 'steps share a column');
  assert.ok(r('sub-step').x > r('sub').x, 'subagent steps sit right of the subagent');
  // Leaves never overlap.
  const leaves = ['a', 'b', 'sub-step', 'more', 'c', 'perm'].map(r).sort((p, q) => p.y - q.y);
  for (let i = 1; i < leaves.length; i++) assert.ok(leaves[i].y >= leaves[i - 1].y + CARD_H, `rows ${i}`);
  // A parent sits between its first and last child.
  assert.ok(r('t1').y >= r('a').y && r('t1').y <= r('sub').y);
  assert.deepEqual(layout.order.slice(0, 4), ['task', 'chat', 's1', 't1']);
  // Folding a node hides its subtree from the layout.
  const folded = layoutGraph(g, new Set(['s1']));
  assert.ok(!folded.rects.has('t1') && !folded.rects.has('sub-step'));
  assert.ok(folded.height < layout.height);
});

test('culling keeps only cards and edges near the view', () => {
  const g = sample();
  const layout = layoutGraph(g);
  const all = visibleIds(layout, { x: 0, y: 0, w: layout.width, h: layout.height });
  assert.equal(all.length, g.nodes.length);
  const corner = visibleIds(layout, { x: 0, y: 0, w: 10, h: 10 }, 0);
  assert.ok(corner.length < g.nodes.length);
  const right = layoutGraph(g).rects.get('sub-step');
  const near = visibleIds(layout, { x: right.x, y: right.y, w: 10, h: 10 }, 0);
  assert.ok(near.includes('sub-step'));
  assert.ok(!near.includes('task'));
  assert.equal(visibleEdges(layout, g.edges, { x: -1e6, y: -1e6, w: 10, h: 10 }, 0).length, 0);
  assert.equal(visibleEdges(layout, g.edges, { x: 0, y: 0, w: layout.width, h: layout.height }).length, g.edges.length);
});

test('edges curve between columns and arc on the left for a handoff', () => {
  const g = sample();
  const layout = layoutGraph(g);
  const flow = edgePath(layout.rects.get('chat'), layout.rects.get('s1'));
  assert.match(flow.d, /^M[\d.]+,[\d.]+ C/);
  const s1 = layout.rects.get('s1');
  const hand = edgePath(s1, layout.rects.get('s2'));
  assert.ok(hand.mid.x < s1.x, 'handoff label sits left of the session column');
  assert.equal(handoffLabel(g.edges[2], () => '14:02'), 'Switched at 14:02, limit reached');
  assert.equal(handoffLabel({ from: 'a', to: 'b', kind: 'handoff' }, () => ''), 'Switched');
});

test('arrow keys move to the parent, the first child and the nearest card in the column', () => {
  const g = sample();
  const layout = layoutGraph(g);
  assert.equal(navigate(layout, g.nodes, null, 'ArrowDown'), 'task', 'no focus starts at the first card');
  assert.equal(navigate(layout, g.nodes, 'task', 'ArrowRight'), 'chat');
  assert.equal(navigate(layout, g.nodes, 'chat', 'ArrowRight'), 's1');
  assert.equal(navigate(layout, g.nodes, 's1', 'ArrowDown'), 's2');
  assert.equal(navigate(layout, g.nodes, 's2', 'ArrowUp'), 's1');
  assert.equal(navigate(layout, g.nodes, 's2', 'ArrowDown'), 's2', 'stays at the bottom');
  assert.equal(navigate(layout, g.nodes, 'perm', 'ArrowLeft'), 't2');
  assert.equal(navigate(layout, g.nodes, 'a', 'ArrowRight'), 'a', 'a leaf has nowhere to go right');
  assert.equal(navigate(layout, g.nodes, 'a', 'ArrowDown'), 'b');
  assert.equal(navigate(layout, g.nodes, 'b', 'End'), layout.order.at(-1));
  assert.equal(navigate(layout, g.nodes, 'b', 'Home'), 'task');
});

test('zoom keeps the pointer still, fit shows everything, reveal brings a card into view', () => {
  const t = zoomAt({ x: 0, y: 0, scale: 1 }, 2, 100, 50);
  assert.deepEqual(t, { x: -100, y: -50, scale: 2 });
  assert.equal(zoomAt({ x: 0, y: 0, scale: 1 }, 100, 0, 0).scale, 2, 'zoom is capped');
  assert.equal(zoomAt({ x: 0, y: 0, scale: 1 }, 0.001, 0, 0).scale, 0.2, 'and floored');
  const layout = { width: 2000, height: 1000 };
  const fit = fitTransform(layout, 1000, 500);
  assert.ok(fit.scale <= 0.5);
  const view = viewRect(fit, 1000, 500);
  assert.ok(view.w >= 2000 && view.h >= 1000);
  assert.equal(fitTransform({ width: 100, height: 100 }, 1000, 1000).scale, 1, 'never above 100%');
  const tall = fitTransform({ width: 500, height: 8000 }, 1000, 400);
  assert.equal(tall.scale, 0.2);
  assert.equal(tall.y + 4000 * tall.scale, 200, 'a graph too tall even at the smallest zoom keeps its middle in view');
  const moved = revealTransform({ x: 0, y: 0, scale: 1 }, { x: 1500, y: 20, w: 200, h: 60 }, 1000, 500);
  assert.ok(moved.x < 0 && 1500 + moved.x + 200 <= 1000);
});

test('the first view opens at what needs the person when the whole graph is too big', () => {
  const g = sample();
  assert.equal(focusNode(g.nodes), 'perm');
  assert.equal(focusNode(g.nodes.filter((node) => node.kind !== 'permission' && node.status !== 'needs_you')), 'b', 'then an error');
  const layout = layoutGraph(g);
  const small = initialView(layout, g.nodes, 400, 200);
  assert.equal(small.focus, 'perm');
  assert.ok(small.transform.scale >= 0.75);
  const r = layout.rects.get('perm');
  const left = r.x * small.transform.scale + small.transform.x;
  assert.ok(left > 0 && left < 400, 'the focused card is on screen');
  const big = initialView(layout, g.nodes, 5000, 3000);
  assert.deepEqual(big.transform, fitTransform(layout, 5000, 3000));
});

test('folded turns say how many one press shows, and the request asks for that many more', () => {
  const g = sample();
  const more = g.nodes.find((node) => node.kind === 'more');
  assert.equal(moreLabel(more, 40), 'Show 40 earlier turns');
  assert.deepEqual(expandAfter({}, more, 40), { s2: 52 });
  const few = { ...more, expand: { key: 's2', hidden: 1, shown: 12 } };
  assert.equal(moreLabel(few, 40), 'Show 1 earlier turn');
  assert.equal(moreLabel({ ...more, title: '3 earlier steps', expand: { key: 't', hidden: 3, shown: 8 } }, 40), 'Show 3 earlier steps');
});

test('the summary counts what needs the person once', () => {
  const g = sample();
  assert.equal(summaryLine(g.nodes), '1 needs you · 1 error');
  const turnError = [n('t', 'turn', 3, undefined, { status: 'error' }), n('x', 'tool', 4, 't', { status: 'error' })];
  assert.equal(summaryLine(turnError), '1 error', 'a failed step and its turn are one error');
  assert.equal(summaryLine([n('s', 'session', 2, undefined, { status: 'working' })]), '1 working');
  assert.equal(summaryLine([]), '');
});

test('the narrow list shows the same nodes indented, and folds', () => {
  const g = sample();
  const rows = treeRows(g.nodes);
  assert.equal(rows.length, g.nodes.length);
  assert.deepEqual(rows.slice(0, 4).map((row) => [row.node.id, row.depth]), [['task', 0], ['chat', 1], ['s1', 2], ['t1', 3]]);
  assert.equal(rows.find((row) => row.node.id === 'sub-step').depth, 5);
  assert.ok(rows.find((row) => row.node.id === 's1').hasChildren);
  assert.equal(rows[0].gap, 'none');
  assert.equal(rows.find((row) => row.node.id === 's1').gap, 'flag', 'space after the outlined chat row');
  for (let i = 1; i < rows.length; i++) {
    if (rows[i].depth < rows[i - 1].depth) assert.equal(rows[i].gap, 'group', `a new group starts at ${rows[i].node.id}`);
  }
  assert.ok(rows.some((row) => row.gap === 'group') && rows.some((row) => row.gap === 'row'));
  const folded = treeRows(g.nodes, new Set(['s1']));
  assert.equal(treeTrunk(g.nodes), 1, 'the task has one chat, so that level draws no guide');
  assert.equal(treeTrunk([n('a', 'task', 0), n('b', 'task', 0)]), 0);
  assert.ok(!folded.some((row) => row.node.id === 't1'));
});

test('2,000 cards lay out and cull quickly', () => {
  const nodes = [n('chat', 'chat', 1)];
  for (let s = 0; s < 4; s++) {
    nodes.push(n(`s${s}`, 'session', 2, 'chat'));
    for (let t = 0; t < 50; t++) {
      nodes.push(n(`s${s}t${t}`, 'turn', 3, `s${s}`));
      for (let k = 0; k < 9; k++) nodes.push(n(`s${s}t${t}k${k}`, 'tool', 4, `s${s}t${t}`));
    }
  }
  assert.ok(nodes.length >= 2000);
  const start = performance.now();
  const layout = layoutGraph({ nodes });
  const laid = performance.now() - start;
  let culled = 0;
  const cullStart = performance.now();
  for (let i = 0; i < 60; i++) culled = visibleIds(layout, viewRect({ x: 0, y: -i * 400, scale: 1 }, 1200, 800)).length;
  const perFrame = (performance.now() - cullStart) / 60;
  assert.ok(culled < 60, `only on-screen cards render (${culled})`);
  assert.ok(laid < 200, `layout took ${laid.toFixed(1)}ms`);
  assert.ok(perFrame < 4, `culling took ${perFrame.toFixed(2)}ms a frame`);
  console.log(`agent graph: ${nodes.length} cards laid out in ${laid.toFixed(1)}ms, culled in ${perFrame.toFixed(2)}ms a frame, ${culled} on screen`);
});
