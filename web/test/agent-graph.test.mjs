import test from 'node:test';
import assert from 'node:assert/strict';
import {
  CALL_OUTCOME, CARD_H, CARD_W, COL_GAP, KIND_ICON, KIND_LABEL, computerUseText, edgePath, expandAfter, fitTransform, focusNode, formatDuration, formatStatsLine, handoffLabel, initialView, layoutGraph, moreLabel, navigate,
  parseGraph, parseSessionDetail, revealTransform, summaryLine, treeRows, treeTrunk, viewRect, visibleEdges, visibleIds, zoomAt,
} from '../app-ui/ui/agent-graph.ts';

const n = (id, kind, rank, parent, over = {}) => ({ id, kind, rank, parent, title: id, subtitle: '', status: 'done', ...over });

/** Task -> chat -> two sessions (handoff) -> subagents, permission, result, collapsed subagents. */
function sample() {
  return parseGraph({
    scope: 'chat', revision: 'r1', expand_step: 40, truncated: false, more_chats: 0, counts: {},
    nodes: [
      n('task', 'task', 0),
      n('chat', 'chat', 1, 'task', { status: 'needs_you' }),
      n('s1', 'session', 2, 'chat', { agent: 'claude-code', session_id: 'cc-1', stats: { turns: 4, tools: 8, skills: 1, mcp: 1, files_changed: 2, duration_ms: 90000, cost_usd: 0.42, cost_trust: 'estimated', error_count: 1 } }),
      n('sub', 'subagent', 3, 's1', { status: 'working', session_id: 'sub-1' }),
      n('s2', 'session', 2, 'chat', { agent: 'codex', status: 'needs_you', session_id: 'cx-1' }),
      n('more', 'more', 3, 's2', { title: '3 more subagents', expand: { key: 'subagents:s2', hidden: 3, shown: 5 } }),
      n('perm', 'permission', 3, 's2', { status: 'needs_you', approval_id: 'ap1' }),
      n('res', 'result', 3, 's2', { title: 'PR #7', status: 'done' }),
      { id: 'bad', kind: 'nonsense', rank: 1 },
      { id: 'chat', kind: 'chat', rank: 1 },
    ],
    edges: [
      { from: 'task', to: 'chat', kind: 'flow' },
      { from: 'chat', to: 's1', kind: 'flow' },
      { from: 's1', to: 's2', kind: 'handoff', at: '2026-12-04T14:02:00Z', reason: 'limit reached' },
      { from: 's2', to: 'perm', kind: 'waiting' },
      { from: 's1', to: 'sub', kind: 'spawned' },
      { from: 's2', to: 'res', kind: 'flow' },
      { from: 'ghost', to: 'chat', kind: 'flow' },
      { from: 'chat', to: 's1', kind: 'teleport' },
    ],
  });
}

test('parsing drops malformed nodes, repeated ids and edges to nowhere', () => {
  const g = sample();
  assert.equal(g.nodes.length, 8);
  assert.ok(!g.nodes.some((node) => node.id === 'bad'));
  assert.equal(g.edges.length, 6);
  assert.equal(g.revision, 'r1');
  assert.equal(parseGraph({}).nodes.length, 0);
  const s1 = g.nodes.find((node) => node.id === 's1');
  assert.equal(s1.stats.turns, 4);
  assert.equal(s1.stats.cost_trust, 'estimated');
});

test('layout puts each kind in its column and a parent level with its children', () => {
  const g = sample();
  const layout = layoutGraph(g);
  const r = (id) => layout.rects.get(id);
  assert.equal(r('chat').x - r('task').x, CARD_W + COL_GAP);
  assert.equal(r('s1').x, r('s2').x, 'sessions share a column');
  assert.equal(r('sub').x, r('perm').x, 'subagents, permissions and results share a column');
  assert.equal(r('res').x, r('perm').x);
  // Leaves never overlap.
  const leaves = ['sub', 'more', 'perm', 'res'].map(r).sort((p, q) => p.y - q.y);
  for (let i = 1; i < leaves.length; i++) assert.ok(leaves[i].y >= leaves[i - 1].y + CARD_H, `rows ${i}`);
  // A parent sits between its first and last child.
  assert.ok(r('s2').y >= r('more').y && r('s2').y <= r('res').y);
  assert.deepEqual(layout.order.slice(0, 4), ['task', 'chat', 's1', 'sub']);
  // Folding a node hides its subtree from the layout.
  const folded = layoutGraph(g, new Set(['s2']));
  assert.ok(!folded.rects.has('perm') && !folded.rects.has('res'));
  assert.ok(folded.height < layout.height);
});

test('culling keeps only cards and edges near the view', () => {
  const g = sample();
  const layout = layoutGraph(g);
  const all = visibleIds(layout, { x: 0, y: 0, w: layout.width, h: layout.height });
  assert.equal(all.length, g.nodes.length);
  const corner = visibleIds(layout, { x: 0, y: 0, w: 10, h: 10 }, 0);
  assert.ok(corner.length < g.nodes.length);
  const right = layoutGraph(g).rects.get('res');
  const near = visibleIds(layout, { x: right.x, y: right.y, w: 10, h: 10 }, 0);
  assert.ok(near.includes('res'));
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
  assert.equal(navigate(layout, g.nodes, 'perm', 'ArrowLeft'), 's2');
  assert.equal(navigate(layout, g.nodes, 'res', 'ArrowRight'), 'res', 'a leaf has nowhere to go right');
  assert.equal(navigate(layout, g.nodes, 'perm', 'ArrowDown'), 'res');
  assert.equal(navigate(layout, g.nodes, 'res', 'End'), layout.order.at(-1));
  assert.equal(navigate(layout, g.nodes, 'res', 'Home'), 'task');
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
  assert.equal(focusNode(g.nodes.filter((node) => node.kind !== 'permission' && node.status !== 'needs_you')), 's1', 'then a session with errors');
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

test('collapsed subagents say how many one press shows, and the request asks for that many more', () => {
  const g = sample();
  const more = g.nodes.find((node) => node.kind === 'more');
  assert.equal(moreLabel(more, 40), 'Show 3 more subagents');
  assert.deepEqual(expandAfter({}, more, 40), { 'subagents:s2': 8 });
  const one = { ...more, expand: { key: 'subagents:s2', hidden: 1, shown: 5 } };
  assert.equal(moreLabel(one, 40), 'Show 1 more subagent');
});

test('the summary counts what needs the person, errors and working', () => {
  const g = sample();
  assert.equal(summaryLine(g.nodes), '1 needs you · 1 error · 1 working');
  assert.equal(summaryLine([n('s', 'session', 2, undefined, { status: 'working' })]), '1 working');
  assert.equal(summaryLine([]), '');
});

test('stats and session detail parse and format cleanly', () => {
  const s1 = sample().nodes.find((node) => node.id === 's1');
  assert.equal(formatDuration(90000), '1m');
  assert.equal(formatStatsLine(s1.stats), '4 turns · 8 tools · 1 skill · 1 MCP · 2 files · 1m · ~$0.42');
  assert.match(formatStatsLine({ ...s1.stats, files_at_least: true }), / · at least 2 files · /, 'shell commands may have changed more');
  const detail = parseSessionDetail({
    session_id: 'cc-1',
    hidden_turns: 0,
    turns: [{ id: 't1', title: 'Turn 1', status: 'done', prompt: 'Hi', steps: [{ id: 'st1', kind: 'tool', title: 'Read', subtitle: 'a.ts', status: 'done', edits_files: false }] }],
  });
  assert.equal(detail.turns.length, 1);
  assert.equal(detail.turns[0].steps[0].title, 'Read');
});

test('computer use is a card under its session with its counts, and unknown counts are not zero', () => {
  const list = [{ at: '2026-12-04T14:00:00Z', title: 'Open Photoshop' }, { at: '2026-12-04T14:01:00Z', title: 'Run 2 steps', detail: 'Clicking Crop, Typing into Search', outcome: 'failed' },
    { at: '2026-12-04T14:02:00Z', title: 'Use the computer', outcome: 'made up' }, { title: 'No time' },
    { at: '2026-12-04T14:03:00Z', title: 'Run 1 step', outcome: 'refused' }, { at: '2026-12-04T14:04:00Z', title: 'Read the window', outcome: 'not_answered' },
    { at: '2026-12-04T14:05:00Z', title: 'Run 4 steps', outcome: 'partial' }, { at: '2026-12-04T14:06:00Z', title: 'Run 1 step', outcome: 'stopped' },
    { at: '2026-12-04T14:07:00Z', title: 'Read the window', outcome: 'toString' }];
  const g = parseGraph({
    nodes: [
      n('chat', 'chat', 1),
      n('s1', 'session', 2, 'chat'),
      n('use', 'computer_use', 3, 's1', { title: 'Computer use: Photoshop', status: 'working', agent: 'claude-code',
        computer_use: { calls: 12, duration_ms: 240000, actions: { looked: 3, acted: 4, pictures: 1, opened: 1, steps: 9 }, stopped: false, hidden_calls: 0, list } }),
      n('old', 'computer_use', 3, 's1', { computer_use: { calls: 1, duration_ms: 0, stopped: true, hidden_calls: 0, list: [] } }),
      n('worker', 'worker', 2, 'chat', { computer_use: { calls: 3 } }),
    ],
    edges: [{ from: 's1', to: 'use', kind: 'spawned' }, { from: 's1', to: 'old', kind: 'spawned' }],
  });
  const use = g.nodes.find((node) => node.id === 'use');
  assert.equal(use.kind, 'computer_use');
  assert.equal(KIND_LABEL.computer_use, 'Computer use');
  assert.equal(KIND_ICON.computer_use, 'pointer');
  assert.equal(g.edges.length, 2);
  assert.equal(computerUseText(use.computer_use), '12 calls · 1 app opened · looked 3 times · acted 4 times (9 steps) · 1 picture');
  assert.deepEqual(use.computer_use.list.map((call) => [call.title, call.detail, call.outcome]),
    [['Open Photoshop', '', undefined], ['Run 2 steps', 'Clicking Crop, Typing into Search', 'failed'], ['Use the computer', '', undefined],
      ['Run 1 step', '', 'refused'], ['Read the window', '', 'not_answered'], ['Run 4 steps', '', 'partial'], ['Run 1 step', '', 'stopped'], ['Read the window', '', undefined]]);
  assert.deepEqual(use.computer_use.list.map((call) => CALL_OUTCOME[call.outcome]),
    [undefined, 'Failed', undefined, 'Not allowed', 'No answer', 'Not all steps ran', 'Stopped by you', undefined]);
  const old = g.nodes.find((node) => node.id === 'old').computer_use;
  assert.equal(old.actions, undefined);
  assert.equal(old.stopped, true);
  assert.equal(computerUseText(old), '1 call', 'counts the history does not hold are left out');
  assert.equal(g.nodes.find((node) => node.id === 'worker').computer_use, undefined, 'only a computer use card carries it');
  const layout = layoutGraph(g);
  assert.equal(layout.rects.get('use').x - layout.rects.get('s1').x, CARD_W + COL_GAP, 'in the column right of its session');
  assert.equal(navigate(layout, g.nodes, 'use', 'ArrowLeft'), 's1');
  assert.equal(focusNode(g.nodes), 'use', 'the graph opens at a computer use that is still going');
  assert.deepEqual(treeRows(g.nodes).map((row) => [row.node.id, row.depth]), [['chat', 0], ['s1', 1], ['use', 2], ['old', 2], ['worker', 1]]);
});

test('the narrow list shows the same nodes indented, and folds', () => {
  const g = sample();
  const rows = treeRows(g.nodes);
  assert.equal(rows.length, g.nodes.length);
  assert.deepEqual(rows.slice(0, 4).map((row) => [row.node.id, row.depth]), [['task', 0], ['chat', 1], ['s1', 2], ['sub', 3]]);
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
  assert.ok(!folded.some((row) => row.node.id === 'sub'));
});

test('2,000 cards lay out and cull quickly', () => {
  const nodes = [n('chat', 'chat', 1)];
  for (let s = 0; s < 40; s++) {
    nodes.push(n(`s${s}`, 'session', 2, 'chat'));
    for (let k = 0; k < 50; k++) nodes.push(n(`s${s}k${k}`, 'subagent', 3, `s${s}`));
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
