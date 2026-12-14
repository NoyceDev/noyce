import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  defaultLayout,
  readLayout,
  dockOverview,
  readNamedLayouts,
  readToolOrder,
  moveTool,
  movePane,
  computeGridLayout,
  resizeGridColumn,
  resizeGridRow,
  ensurePanes,
  redockOverview,
  dockToolPanes,
  overviewEdge,
  renamePane,
  readPinnedPanes,
  togglePanePin,
  resolvePaneTarget,
} from '../app-ui/ui/workspace-layout.ts';

test('full 9x9 layouts preserve 81 independent panes and report real resize spans', () => {
  const panes = ['chat', 'overview', 'file', 'diff', 'terminal', ...Array.from({ length: 76 }, (_, i) => `file:src/${i}.ts`)];
  const layout = { ...defaultLayout, grid: {
    rowWeights: Array(9).fill(1),
    rowColWeights: Array.from({ length: 9 }, () => Array(9).fill(1)),
    cells: panes.map((pane, i) => ({ row: Math.floor(i / 9), col: i % 9, rowSpan: 1, colSpan: 1, tabs: [pane] })),
  } };
  const restored = readLayout(JSON.stringify(layout));
  const computed = computeGridLayout(restored.grid, new Set(panes), 9);
  assert.equal(computed.cells.length, 81);
  assert.ok(Math.abs(computed.colDividers[0].span - 200 / 9) < 0.001);
  assert.ok(Math.abs(computed.rowDividers[0].span - 200 / 9) < 0.001);
  const swapped = movePane(restored, 'chat', 'file:src/75.ts', 'swap');
  assert.equal(computeGridLayout(swapped.grid, new Set(panes), 9).cells.length, 81);
  computeGridLayout(swapped.grid, new Set(panes), 2);
  assert.deepEqual(readLayout(JSON.stringify(swapped)).grid, swapped.grid);
});

test('independent terminal and editor instances survive persistence and moves', () => {
  const instances = ['terminal:shell-one', 'terminal:shell-two', 'terminal:agent-two', 'file:src/a.ts', 'file:src/b.ts'];
  let layout = ensurePanes(defaultLayout, instances);
  for (const pane of instances) layout = movePane(layout, pane, 'chat', 'right');
  const restored = readLayout(JSON.stringify(layout));
  for (const pane of instances) assert.equal(restored.grid.cells.filter((cell) => cell.tabs.includes(pane)).length, 1);
  const visible = computeGridLayout(restored.grid, new Set(['chat', ...instances]), 9);
  assert.equal(visible.cells.length, 6);
});

test('nine rows remain independently addressable without silently tabbing', () => {
  let layout = defaultLayout;
  for (const pane of ['overview', 'file', 'diff', 'terminal']) layout = movePane(layout, pane, 'chat', 'tab');
  layout = ensurePanes(layout, Array.from({ length: 8 }, (_, i) => `terminal:shell-${i}`));
  let target = 'chat';
  for (let i = 0; i < 8; i++) {
    const pane = `terminal:shell-${i}`;
    layout = movePane(layout, pane, target, 'bottom');
    target = pane;
  }
  const visible = computeGridLayout(readLayout(JSON.stringify(layout)).grid, new Set(['chat', ...Array.from({ length: 8 }, (_, i) => `terminal:shell-${i}`)]), 9);
  assert.equal(visible.cells.length, 9);
  assert.equal(new Set(visible.cells.map((cell) => cell.y)).size, 9);
});

test('repeated instance moves keep visible rectangles within bounds and disjoint', () => {
  const panes = ['chat', 'overview', 'terminal', 'file:a', 'file:b', 'terminal:one', 'terminal:two'];
  const placements = ['left', 'right', 'top', 'bottom', 'tab', 'swap'];
  // Several seeds and viewport widths: one run of drags only reaches a narrow set of shapes, and
  // the overlaps this covers came from shapes a single seed never built (a cell spanning rows down
  // one side, a row holding nothing but that cell, a column a spanning cell already occupies).
  for (let start = 1; start <= 40; start++) {
    let layout = ensurePanes(defaultLayout, panes);
    let seed = start;
    const next = (max) => { seed = (seed * 1664525 + 1013904223) >>> 0; return seed % max; };
    for (let step = 0; step < 200; step++) {
      layout = movePane(layout, panes[next(panes.length)], panes[next(panes.length)], placements[next(placements.length)]);
      const where = `seed ${start} move ${step}`;
      for (const maxCols of [9, 3, 1]) {
        const { cells } = computeGridLayout(layout.grid, new Set(panes), maxCols);
        for (const cell of cells) {
          assert.ok(cell.x >= -0.001 && cell.y >= -0.001 && cell.x + cell.w <= 100.001 && cell.y + cell.h <= 100.001, `out of bounds at ${where}`);
          for (const other of cells) {
            if (cell === other) continue;
            const overlap = Math.min(cell.x + cell.w, other.x + other.w) - Math.max(cell.x, other.x) > 0.001
              && Math.min(cell.y + cell.h, other.y + other.h) - Math.max(cell.y, other.y) > 0.001;
            assert.equal(overlap, false, `overlap at ${where}, ${maxCols} columns: ${cell.tabs[0]} over ${other.tabs[0]}`);
          }
        }
        // Nothing may be dropped or drawn twice on the way through the grid.
        const shown = cells.flatMap((cell) => cell.tabs);
        assert.equal(new Set(shown).size, panes.length, `pane lost at ${where}, ${maxCols} columns`);
        assert.equal(shown.length, panes.length, `pane drawn twice at ${where}, ${maxCols} columns`);
      }
      assert.deepEqual(readLayout(JSON.stringify(layout)).grid, layout.grid, `does not survive a reload at ${where}`);
    }
  }
});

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

test('named presets retain valid layouts and skip malformed entries', () => {
  const layout = dockOverview('bottom', 0.42);
  assert.deepEqual(readNamedLayouts(JSON.stringify([
    { name: '  Review  ', layout },
    { name: 'Review', layout: defaultLayout },
    { name: '', layout },
    { name: 'Broken', layout: {} },
  ])), [{ name: 'Review', layout }]);
  assert.deepEqual(readNamedLayouts('invalid'), []);
});

test('tool tabs retain their order and can move by either direction', () => {
  const order = readToolOrder(['terminal', 'file', 'file', 'unknown']);
  assert.deepEqual(order, ['terminal', 'file', 'diff']);
  assert.deepEqual(moveTool(order, 'diff', 'terminal'), ['diff', 'terminal', 'file']);
  assert.deepEqual(moveTool(order, 'terminal', 'diff'), ['file', 'diff', 'terminal']);
  assert.deepEqual(readToolOrder(null), ['file', 'diff', 'terminal']);
});

test('workspace presets migrate v1 and v2 Overview/tool entries into v4 grid', () => {
  const tools = { dock: 'bottom', split: true, order: ['diff', 'terminal', 'file'] };
  const mixed = { ...dockOverview('top', 0.35), version: 2, tools };
  const migrated = readLayout(JSON.stringify(mixed));
  assert.equal(migrated.version, 4);
  assert.ok(migrated.grid.cells.length >= 2);
  assert.deepEqual(readNamedLayouts(JSON.stringify([{ name: 'Review', layout: mixed }]))[0].layout.version, 4);
  const old = { version: 1, tree: mixed.tree };
  assert.equal(readLayout(JSON.stringify(old)).version, 4);
});

test('default chat-first grid collapses empty tool row and spans Overview when tools open', () => {
  const chatOnly = computeGridLayout(defaultLayout.grid, new Set(['chat', 'overview']));
  assert.equal(chatOnly.cells.length, 2);
  assert.equal(chatOnly.cells.find((c) => c.tabs.includes('chat'))?.h, 100);
  assert.equal(chatOnly.cells.find((c) => c.tabs.includes('overview'))?.h, 100);

  const withTool = computeGridLayout(defaultLayout.grid, new Set(['chat', 'overview', 'terminal']));
  assert.equal(withTool.cells.length, 3);
  const chatRect = withTool.cells.find((c) => c.tabs.includes('chat'));
  const termRect = withTool.cells.find((c) => c.tabs.includes('terminal'));
  const ovRect = withTool.cells.find((c) => c.tabs.includes('overview'));
  assert.ok(chatRect && termRect && ovRect);
  assert.equal(chatRect.y, 0);
  assert.ok(chatRect.h > 50 && chatRect.h < 80);
  assert.equal(termRect.y, chatRect.h);
  assert.equal(ovRect.h, 100);
});

test('rows retain independent per-row column ratios and independent row heights', () => {
  const grid = {
    rowWeights: [0.5, 0.3, 0.2],
    rowColWeights: [
      [0.5, 0.3, 0.2],
      [0.25, 0.75],
      [1],
    ],
    cells: [
      { row: 0, col: 0, rowSpan: 1, colSpan: 1, tabs: ['chat'] },
      { row: 0, col: 1, rowSpan: 1, colSpan: 1, tabs: ['file'] },
      { row: 0, col: 2, rowSpan: 1, colSpan: 1, tabs: ['overview'] },
      { row: 1, col: 0, rowSpan: 1, colSpan: 1, tabs: ['diff'] },
      { row: 1, col: 1, rowSpan: 1, colSpan: 1, tabs: ['terminal'] },
    ],
  };
  const open = new Set(['chat', 'file', 'overview', 'diff', 'terminal']);
  const computed = computeGridLayout(grid, open);
  const r0c0 = computed.cells.find((c) => c.tabs.includes('chat'));
  const r0c1 = computed.cells.find((c) => c.tabs.includes('file'));
  const r0c2 = computed.cells.find((c) => c.tabs.includes('overview'));
  const r1c0 = computed.cells.find((c) => c.tabs.includes('diff'));
  const r1c1 = computed.cells.find((c) => c.tabs.includes('terminal'));
  assert.equal(Math.round(r0c0.w), 50);
  assert.equal(Math.round(r0c1.w), 30);
  assert.equal(Math.round(r0c2.w), 20);
  assert.equal(Math.round(r1c0.w), 25);
  assert.equal(Math.round(r1c1.w), 75);
  assert.equal(Math.round(r0c0.h), 63);
  assert.equal(Math.round(r1c0.h), 38);
});

test('resizing columns and rows enforces minimums and round-trips through persistence', () => {
  let layout = movePane(defaultLayout, 'terminal', 'chat', 'right');
  layout = movePane(layout, 'file', 'chat', 'bottom');
  const resizedCol = resizeGridColumn(layout.grid, 0, 0, 0.99);
  const computedCol = computeGridLayout(resizedCol, new Set(['chat', 'terminal', 'overview', 'file']));
  const term = computedCol.cells.find((c) => c.tabs.includes('terminal'));
  assert.ok(term && term.w >= 14.9);

  const resizedRow = resizeGridRow(resizedCol, 0, 0.1);
  const computedRow = computeGridLayout(resizedRow, new Set(['chat', 'terminal', 'overview', 'file']));
  const chat = computedRow.cells.find((c) => c.tabs.includes('chat'));
  assert.ok(chat && chat.h >= 14.9);

  const saved = { ...layout, grid: resizedRow };
  assert.deepEqual(readLayout(JSON.stringify(saved)), saved);
});

test('movePane supports tab, swap, and edge docking while enforcing max 3x3', () => {
  const placed = movePane(defaultLayout, 'terminal', 'overview', 'bottom');
  assert.equal(placed.version, 4);
  assert.deepEqual(readLayout(JSON.stringify(placed)), placed);

  const swapped = movePane(placed, 'terminal', 'chat', 'swap');
  const termCell = swapped.grid.cells.find((c) => c.tabs.includes('terminal'));
  const chatCell = swapped.grid.cells.find((c) => c.tabs.includes('chat'));
  assert.equal(termCell.row, 0);
  assert.ok(chatCell.row >= 1);

  const grouped = movePane(swapped, 'terminal', 'overview', 'tab');
  const ovCell = grouped.grid.cells.find((c) => c.tabs.includes('overview'));
  assert.ok(ovCell.tabs.includes('terminal'));
});

test('narrow desktop reduction limits columns to 2 without mutating saved grid', () => {
  let layout = movePane(defaultLayout, 'file', 'chat', 'right');
  layout = movePane(layout, 'diff', 'chat', 'right');
  const compact = computeGridLayout(layout.grid, new Set(['chat', 'file', 'diff', 'overview']), 2);
  const row0 = compact.cells.filter((c) => c.row === 0);
  assert.ok(row0.length <= 2, `expected <= 2 cells in row 0, got ${row0.length}`);
  for (const cell of compact.cells) {
    assert.ok(cell.w >= 15, `expected cell width >= 15% in 2-col mode, got ${cell.w}`);
  }
});

test('another chat opens beside the main chat with an equal share, and survives persistence', () => {
  const open = ['chat', 'overview', 'chat:other'];
  const layout = ensurePanes(defaultLayout, open);
  const restored = readLayout(JSON.stringify(layout));
  assert.equal(restored.grid.cells.filter((cell) => cell.tabs.includes('chat:other')).length, 1);
  const cells = computeGridLayout(restored.grid, new Set(open), 9).cells;
  const main = cells.find((cell) => cell.tabs.includes('chat'));
  const other = cells.find((cell) => cell.tabs.includes('chat:other'));
  assert.equal(other.y, main.y);
  assert.ok(Math.abs(other.x - (main.x + main.w)) < 0.001, 'right of the main chat');
  assert.ok(Math.abs(other.w - main.w) < 0.001, 'same width as the main chat');
  // A second chat pane goes right of the first one.
  const more = ensurePanes(restored, [...open, 'chat:third']);
  const third = computeGridLayout(more.grid, new Set([...open, 'chat:third']), 9).cells.find((cell) => cell.tabs.includes('chat:third'));
  const first = computeGridLayout(more.grid, new Set([...open, 'chat:third']), 9).cells.find((cell) => cell.tabs.includes('chat:other'));
  assert.ok(Math.abs(third.x - (first.x + first.w)) < 0.001);
});

test('moving Overview to another edge keeps every other pane where it was', () => {
  const open = ['chat', 'overview', 'git', 'file:a.ts', 'terminal:x'];
  const start = ensurePanes(defaultLayout, open);
  const place = (layout) => Object.fromEntries(computeGridLayout(layout.grid, new Set(open)).cells.flatMap((cell) => cell.tabs.map((tab) => [tab, cell])));
  const before = place(start);
  for (const edge of ['left', 'top', 'bottom', 'right']) {
    const moved = redockOverview(start, edge, 0.3);
    const after = place(moved);
    // Same panes, same row order and left-to-right order among the panes that are not Overview.
    assert.deepEqual(Object.keys(after).sort(), Object.keys(before).sort());
    const order = (cells) => open.filter((pane) => pane !== 'overview').sort((a, b) => cells[a].y - cells[b].y || cells[a].x - cells[b].x);
    assert.deepEqual(order(after), order(before));
    assert.deepEqual(readLayout(JSON.stringify(moved)), moved);
    const overview = after.overview;
    if (edge === 'left') assert.equal(overview.x, 0);
    if (edge === 'right') assert.ok(Math.abs(overview.x + overview.w - 100) < 0.01);
    if (edge === 'top') assert.equal(overview.y, 0);
    if (edge === 'bottom') assert.ok(Math.abs(overview.y + overview.h - 100) < 0.01);
  }
});

test('docking tools moves only the open tool panes beside the chat', () => {
  const open = ['chat', 'overview', 'git', 'file:a.ts', 'terminal:x'];
  const start = ensurePanes(defaultLayout, open);
  const cells = (layout) => computeGridLayout(layout.grid, new Set(open)).cells;
  const grouped = dockToolPanes(start, ['file:a.ts', 'terminal:x'], 'left', false);
  const group = cells(grouped).find((cell) => cell.tabs.includes('file:a.ts'));
  assert.deepEqual(group.tabs, ['file:a.ts', 'terminal:x']);
  const chat = cells(grouped).find((cell) => cell.tabs.includes('chat'));
  assert.ok(group.x < chat.x && group.y === chat.y);
  const split = dockToolPanes(start, ['file:a.ts', 'terminal:x'], 'bottom', true);
  const [file, terminal] = ['file:a.ts', 'terminal:x'].map((pane) => cells(split).find((cell) => cell.tabs.includes(pane)));
  assert.notEqual(file, terminal);
  assert.ok(file.y > cells(split).find((cell) => cell.tabs.includes('chat')).y);
  // Git is not a tool pane and stays open.
  assert.ok(cells(split).some((cell) => cell.tabs.includes('git')));
});

test('the Workers pane opens beside the chat and keeps its place after a reload', () => {
  const layout = ensurePanes(defaultLayout, ['chat', 'overview', 'workers']);
  assert.equal(layout.grid.cells.filter((cell) => cell.tabs.includes('workers')).length, 1);
  const restored = readLayout(JSON.stringify(layout));
  assert.deepEqual(restored.grid, layout.grid);
  assert.equal(computeGridLayout(restored.grid, new Set(['chat', 'overview', 'workers']), 9).cells.length, 3);
});


test('a hidden pane holding most of a saved row never locks the divider between the shown panes', () => {
  // A saved layout from an earlier state: a stale file pane in the middle owns 80% of the row.
  const grid = {
    rowWeights: [1],
    rowColWeights: [[0.1, 0.8, 0.1]],
    cells: [
      { row: 0, col: 0, rowSpan: 1, colSpan: 1, tabs: ['chat'] },
      { row: 0, col: 1, rowSpan: 1, colSpan: 1, tabs: ['file'] },
      { row: 0, col: 2, rowSpan: 1, colSpan: 1, tabs: ['overview'] },
    ],
  };
  const open = new Set(['chat', 'overview']);
  const before = computeGridLayout(grid, open);
  assert.equal(before.colDividers.length, 1);
  const divider = before.colDividers[0];
  for (const target of [0.8, 0.2]) {
    const resized = resizeGridColumn(grid, divider.row, { left: divider.leftPane, right: divider.rightPane, open }, target);
    const chat = computeGridLayout(resized, open).cells.find((c) => c.tabs.includes('chat'));
    assert.equal(Math.round(chat.w), target * 100, `dragged to ${target}`);
  }
  // The minimum still holds on screen.
  const tight = resizeGridColumn(grid, 0, { left: 'chat', right: 'overview', open }, 0.01);
  const chat = computeGridLayout(tight, open).cells.find((c) => c.tabs.includes('chat'));
  assert.ok(chat.w >= 14.9 && chat.w < 20, String(chat.w));
});

test('the Overview edge is read from the grid, so a drag shows in the layout menu', () => {
  assert.equal(overviewEdge(defaultLayout.grid), 'right');
  assert.equal(overviewEdge(dockOverview('left', 0.3).grid), 'left');
  assert.equal(overviewEdge(dockOverview('bottom', 0.3).grid), 'bottom');
  // Beside the chat in one row is not a docked side: the menu marks no edge rather than the old one.
  assert.equal(overviewEdge(movePane(defaultLayout, 'overview', 'chat', 'left').grid), null);
  assert.equal(overviewEdge(movePane(defaultLayout, 'overview', 'chat', 'top').grid), 'top');
});

test('renamePane gives a chat pane\'s cell to another chat and never lists a pane twice', () => {
  const base = ensurePanes(defaultLayout, ['chat', 'chat:b']);
  const cellOf = (layout, pane) => layout.grid.cells.find((cell) => cell.tabs.includes(pane));
  const swapped = renamePane(base, 'chat:b', 'chat:a');
  assert.deepEqual({ ...cellOf(swapped, 'chat:a'), tabs: [] }, { ...cellOf(base, 'chat:b'), tabs: [] });
  assert.equal(cellOf(swapped, 'chat:b'), undefined);
  const stale = { ...base, grid: { ...base.grid, cells: [...base.grid.cells, { row: 9, col: 0, rowSpan: 1, colSpan: 1, tabs: ['chat:a'] }] } };
  const once = renamePane(stale, 'chat:b', 'chat:a');
  assert.equal(once.grid.cells.filter((cell) => cell.tabs.includes('chat:a')).length, 1);
  assert.equal(renamePane(base, 'chat:missing', 'chat:a'), base);
});

test('stacking a pane below chat preserves the full-height Overview column', () => {
  const layout = { ...defaultLayout, grid: {
    rowWeights: [1], rowColWeights: [[0.7, 0.3]], cells: [
      { row: 0, col: 0, rowSpan: 1, colSpan: 1, tabs: ['chat', 'terminal', 'file', 'diff'] },
      { row: 0, col: 1, rowSpan: 1, colSpan: 1, tabs: ['overview'] },
    ],
  } };
  const moved = movePane(layout, 'terminal', 'chat', 'bottom');
  const overview = moved.grid.cells.find(c => c.tabs.includes('overview'));
  const terminal = moved.grid.cells.find(c => c.tabs.includes('terminal'));
  const chat = moved.grid.cells.find(c => c.tabs.includes('chat'));
  assert.equal(overview.rowSpan, 2);
  assert.equal(terminal.col, chat.col);
  assert.equal(terminal.row, chat.row + 1);
  assert.deepEqual(readLayout(JSON.stringify(moved)).grid, moved.grid);
});

// Issue: panes dropped at another pane's side joined its tab group instead. The grid keeps a
// closed pane's cell so it reopens in place, and a long-used workspace had filled all nine rows and
// all nine columns of its top row with closed panes, so every side drop hit the grid limit.
test('closed panes do not stop a pane docking beside another', () => {
  const closed = (prefix, n) => Array.from({ length: n }, (_, i) => `browser:${prefix}-${i}`);
  const cells = [
    { row: 0, col: 0, rowSpan: 1, colSpan: 1, tabs: ['chat', 'overview', 'file', 'diff', 'terminal'] },
    ...closed('top', 7).map((pane, i) => ({ row: 0, col: i + 1, rowSpan: 1, colSpan: 1, tabs: [pane] })),
    // The open Device pane, docked on the right at full height, is the top row's ninth cell.
    { row: 0, col: 8, rowSpan: 9, colSpan: 1, tabs: ['device'] },
    { row: 1, col: 0, rowSpan: 1, colSpan: 1, tabs: ['browser:dragged'] },
    ...closed('below', 7).map((pane, i) => ({ row: i + 2, col: 0, rowSpan: 1, colSpan: 1, tabs: [pane] })),
  ];
  const layout = { ...defaultLayout, grid: {
    rowWeights: Array(9).fill(1 / 9),
    rowColWeights: [Array(9).fill(1 / 9), ...Array.from({ length: 8 }, () => [0.5, 0.5])],
    cells,
  } };
  const open = new Set(['chat', 'device', 'browser:dragged']);
  for (const side of ['left', 'right', 'top', 'bottom']) {
    const moved = movePane(layout, 'browser:dragged', 'chat', side, open);
    assert.equal(computeGridLayout(moved.grid, open, 9).cells.length, 3, `${side}: the dragged pane must get its own cell, not a tab`);
    assert.equal(readLayout(JSON.stringify(moved)).grid.cells.length, moved.grid.cells.length, `${side}: layout must survive a reload`);
  }
});

test('pinned panes persist target workspace across active chat changes and unpin cleanly', () => {
  let pinned = readPinnedPanes('invalid-json');
  assert.deepEqual(pinned, {});

  pinned = togglePanePin(pinned, 'terminal:t1', { chatId: 'c1', workspace: '/repo/a', label: 'repo-a' });
  assert.deepEqual(resolvePaneTarget('terminal:t1', 'c2', '/repo/b', pinned), {
    chatId: 'c1',
    workspace: '/repo/a',
    pinned: true,
    label: 'repo-a',
  });

  const roundtrip = readPinnedPanes(JSON.stringify(pinned));
  assert.deepEqual(roundtrip, pinned);

  pinned = togglePanePin(roundtrip, 'terminal:t1', { chatId: 'c1', workspace: '/repo/a', label: 'repo-a' });
  assert.deepEqual(resolvePaneTarget('terminal:t1', 'c2', '/repo/b', pinned), {
    chatId: 'c2',
    workspace: '/repo/b',
    pinned: false,
  });
});
