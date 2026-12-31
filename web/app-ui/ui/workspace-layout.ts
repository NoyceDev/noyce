export type DockEdge = 'left' | 'right' | 'top' | 'bottom';
export type Placement = DockEdge | 'tab' | 'swap';
type Pane = 'chat' | 'overview';
type Split = { axis: 'row' | 'column'; first: Pane; second: Pane; ratio: number };
export type ToolLayout = { dock: DockEdge; split: boolean; order: ToolName[] };

export const toolNames = ['file', 'diff', 'terminal'] as const;
export type ToolName = typeof toolNames[number];
export type WorkspacePane = Pane | ToolName | 'git' | 'workers' | 'spotify' | 'device' | `terminal:${string}` | `file:${string}` | `browser:${string}` | `chat:${string}` | `pr:${string}` | `graph:${string}` | `task:${string}` | `plugin:${string}`;
export const GRID_LIMIT = 9;
const isPane = (value: unknown): value is WorkspacePane => typeof value === 'string' && (value === 'git' || value === 'workers' || value === 'spotify' || value === 'device' || workspacePanes.includes(value as Pane | ToolName) || /^(terminal|file|browser|chat|pr|graph|task|plugin):[^\x00-\x1f]{1,1024}$/.test(value));
export const workspacePanes = ['chat', 'overview', ...toolNames] as const;
const isCorePane = (pane: WorkspacePane) => (workspacePanes as readonly string[]).includes(pane);

export type SplitTree = { tabs: WorkspacePane[] } | {
  axis: 'row' | 'column';
  first: SplitTree;
  second: SplitTree;
  ratio: number;
};

export type GridCell = {
  row: number;
  col: number;
  rowSpan: number;
  colSpan: number;
  tabs: WorkspacePane[];
};

export type GridModel = {
  rowWeights: number[];
  rowColWeights: number[][];
  cells: GridCell[];
};

export type Layout = {
  version: 1 | 2 | 3 | 4;
  tree: Split;
  tools?: ToolLayout;
  splitTree?: SplitTree;
  grid: GridModel;
};

const MIN_RATIO = 0.15;
const clamp = (value: number, min = MIN_RATIO, max = 1 - MIN_RATIO) => Math.max(min, Math.min(max, value));

export function readToolDock(value: unknown): DockEdge {
  return value === 'left' || value === 'top' || value === 'bottom' ? value : 'right';
}

export function readToolOrder(value: unknown): ToolName[] {
  const order: ToolName[] = [];
  if (Array.isArray(value)) {
    for (const entry of value) {
      if (toolNames.includes(entry) && !order.includes(entry)) order.push(entry);
    }
  }
  return [...order, ...toolNames.filter((name) => !order.includes(name))];
}

export function moveTool(order: ToolName[], tool: ToolName, target: ToolName): ToolName[] {
  const index = order.indexOf(target);
  if (tool === target || index < 0 || !order.includes(tool)) return order;
  const next = order.filter((name) => name !== tool);
  next.splice(index, 0, tool);
  return next;
}

function gridForOverview(edge: DockEdge, rawRatio: number, order: ToolName[] = [...toolNames], splitTools = false): GridModel {
  const ratio = clamp(rawRatio, 0.15, 0.75);
  const toolCells: GridCell[] = splitTools
    ? order.map((tool, index) => ({ row: 1, col: index, rowSpan: 1, colSpan: 1, tabs: [tool] }))
    : [{ row: 1, col: 0, rowSpan: 1, colSpan: 2, tabs: [...order] }];
  if (edge === 'left') {
    const shifted = toolCells.map((cell) => ({ ...cell, col: cell.col + 1 }));
    return {
      rowWeights: [0.55, 0.45, 0.3],
      rowColWeights: [[ratio, 1 - ratio], splitTools ? [ratio, ...(order.map(() => (1 - ratio) / order.length))] : [ratio, 1 - ratio], [1]],
      cells: [
        { row: 0, col: 0, rowSpan: 2, colSpan: 1, tabs: ['overview'] },
        { row: 0, col: 1, rowSpan: 1, colSpan: 2, tabs: ['chat'] },
        ...shifted,
      ],
    };
  }
  if (edge === 'top') {
    return {
      rowWeights: [ratio, (1 - ratio) * 0.55, (1 - ratio) * 0.45],
      rowColWeights: [[1], [1], splitTools ? order.map(() => 1 / order.length) : [1]],
      cells: [
        { row: 0, col: 0, rowSpan: 1, colSpan: 3, tabs: ['overview'] },
        { row: 1, col: 0, rowSpan: 1, colSpan: 3, tabs: ['chat'] },
        ...toolCells.map((cell) => ({ ...cell, row: 2 })),
      ],
    };
  }
  if (edge === 'bottom') {
    return {
      rowWeights: [(1 - ratio) * 0.55, (1 - ratio) * 0.45, ratio],
      rowColWeights: [[1], splitTools ? order.map(() => 1 / order.length) : [1], [1]],
      cells: [
        { row: 0, col: 0, rowSpan: 1, colSpan: 3, tabs: ['chat'] },
        ...toolCells,
        { row: 2, col: 0, rowSpan: 1, colSpan: 3, tabs: ['overview'] },
      ],
    };
  }
  return {
    rowWeights: [0.55, 0.45, 0.3],
    rowColWeights: [[1 - ratio, ratio], splitTools ? [...(order.map(() => (1 - ratio) / order.length)), ratio] : [1 - ratio, ratio], [1]],
    cells: [
      { row: 0, col: 0, rowSpan: 1, colSpan: 2, tabs: ['chat'] },
      ...toolCells,
      { row: 0, col: 2, rowSpan: 2, colSpan: 1, tabs: ['overview'] },
    ],
  };
}

export function dockOverview(edge: DockEdge, ratio: number): Layout {
  const leading = edge === 'left' || edge === 'top';
  const bounded = clamp(ratio, 0.15, 0.75);
  return {
    version: 4,
    tree: {
      axis: edge === 'left' || edge === 'right' ? 'row' : 'column',
      first: leading ? 'overview' : 'chat',
      second: leading ? 'chat' : 'overview',
      ratio: bounded,
    },
    grid: gridForOverview(edge, bounded),
  };
}

export const defaultLayout: Layout = dockOverview('right', 0.3);

/**
 * Moves Overview to `edge` at `ratio` and leaves every other pane where it is. Only when the grid
 * has no room for Overview on that edge (nine columns or rows already) is the default grid used.
 */
export function redockOverview(layout: Layout, edge: DockEdge, rawRatio: number): Layout {
  const fresh = dockOverview(edge, rawRatio);
  const ratio = fresh.tree.ratio;
  const withTools = (grid: GridModel): Layout => ({ ...fresh, ...(layout.tools && { tools: layout.tools }), grid });
  const held = layout.grid.cells.find((cell) => cell.tabs.includes('overview'));
  // Drop Overview's own column weight before the grid is compacted, so the others keep their shares.
  const rowColWeights = layout.grid.rowColWeights.map((weights, row) => {
    if (!held || held.tabs.length > 1 || row < held.row || row >= held.row + held.rowSpan) return [...weights];
    const index = rowCells(layout.grid, row).indexOf(held);
    return index >= 0 && weights.length > 1 ? weights.filter((_, i) => i !== index) : [...weights];
  });
  const cells = layout.grid.cells
    .map((cell) => ({ ...cell, tabs: cell.tabs.filter((tab) => tab !== 'overview') }))
    .filter((cell) => cell.tabs.length > 0);
  if (!cells.length) return withTools(fresh.grid);
  const rest = normalizeGrid({ ...layout.grid, rowColWeights, cells });
  const rows = [...new Set(rest.cells.map((cell) => cell.row))].length;
  const widest = Math.max(...Array.from({ length: rows }, (_, row) => rowCells(rest, row).length));
  const overview: GridCell = { row: 0, col: 0, rowSpan: 1, colSpan: 1, tabs: ['overview'] };

  if (edge === 'left' || edge === 'right') {
    if (widest >= GRID_LIMIT) return withTools(fresh.grid);
    const maxCol = Math.max(...rest.cells.map((cell) => cell.col));
    const shifted = rest.cells.map((cell) => ({ ...cell, col: edge === 'left' ? cell.col + 1 : cell.col }));
    Object.assign(overview, { rowSpan: rows, col: edge === 'left' ? 0 : Math.min(GRID_LIMIT - 1, maxCol + 1) });
    const grid: GridModel = { ...rest, cells: edge === 'left' ? [overview, ...shifted] : [...shifted, overview] };
    grid.rowColWeights = rest.rowWeights.map((_, row) => {
      if (row >= rows) return rest.rowColWeights[row] ?? [1];
      const old = normalizeWeights(rest.rowColWeights[row]?.length ? rest.rowColWeights[row] : [1]);
      let next = 0;
      return rowCells(grid, row).map((cell) => (cell === overview ? ratio : (old[next++] ?? 1 / old.length) * (1 - ratio)));
    });
    return withTools(grid);
  }

  if (rows >= GRID_LIMIT) return withTools(fresh.grid);
  const top = edge === 'top';
  const moved = rest.cells.map((cell) => ({ ...cell, row: top ? cell.row + 1 : cell.row }));
  overview.row = top ? 0 : rows;
  const heights = normalizeWeights(rest.rowWeights.slice(0, rows)).map((h) => h * (1 - ratio));
  const used = top ? [ratio, ...heights] : [...heights, ratio];
  const usedCols = top ? [[1], ...rest.rowColWeights.slice(0, rows)] : [...rest.rowColWeights.slice(0, rows), [1]];
  const pad = Math.max(0, 3 - used.length);
  return withTools({
    rowWeights: [...used, ...Array(pad).fill(0.3)],
    rowColWeights: [...usedCols.map((weights) => [...weights]), ...Array.from({ length: pad }, () => [1])],
    cells: top ? [overview, ...moved] : [...moved, overview],
  });
}

/** Tool panes are the file, diff and terminal views, including every open file and terminal. */
/**
 * Where Overview sits, read from the grid itself (drag and drop moves panes without touching any
 * stored edge). Null when it is not against one side, for example between two panes.
 */
export function overviewEdge(grid: GridModel): DockEdge | null {
  const cell = grid.cells.find((c) => c.tabs.includes('overview'));
  if (!cell) return null;
  const rows = [...new Set(grid.cells.flatMap((c) => Array.from({ length: c.rowSpan }, (_, i) => c.row + i)))].sort((a, b) => a - b);
  const spansAll = rows.every((r) => r >= cell.row && r < cell.row + cell.rowSpan);
  if (spansAll && grid.cells.length > 1) {
    const cols = grid.cells.map((c) => c.col);
    if (cell.col === Math.min(...cols)) return 'left';
    if (cell.col === Math.max(...cols)) return 'right';
    return null;
  }
  const alone = grid.cells.every((c) => c === cell || c.row + c.rowSpan <= cell.row || c.row >= cell.row + cell.rowSpan);
  if (alone && cell.row === rows[0]) return 'top';
  if (alone && cell.row + cell.rowSpan - 1 === rows[rows.length - 1]) return 'bottom';
  return null;
}

export function isToolPane(pane: WorkspacePane): boolean {
  return pane === 'file' || pane === 'diff' || pane === 'terminal' || pane.startsWith('file:') || pane.startsWith('terminal:');
}

/**
 * Puts the open tool panes on one side of the chat: grouped as tabs, or side by side when `split`.
 * Every other pane keeps its place.
 */
export function dockToolPanes(layout: Layout, tools: readonly WorkspacePane[], edge: DockEdge, split: boolean): Layout {
  const open = tools.filter((pane) => isToolPane(pane) && layout.grid.cells.some((cell) => cell.tabs.includes(pane)));
  if (!open.length) return layout;
  const beside = (from: Layout, pane: WorkspacePane, target: WorkspacePane, side: DockEdge) =>
    (side === 'left' || side === 'right' ? besideAsEqual(from, pane, target, side) : movePane(from, pane, target, side));
  let next = beside(layout, open[0], 'chat', edge);
  for (let i = 1; i < open.length; i++) next = split ? beside(next, open[i], open[i - 1], 'right') : movePane(next, open[i], open[0], 'tab');
  return next;
}

function parseSplitTree(value: unknown): SplitTree | undefined {
  const panes = new Set<WorkspacePane>();
  const visit = (input: unknown, depth: number): SplitTree | undefined => {
    if (!input || typeof input !== 'object' || depth >= workspacePanes.length) return;
    const node = input as SplitTree;
    if ('tabs' in node) {
      if (!Array.isArray(node.tabs) || !node.tabs.length || node.tabs.length > workspacePanes.length) return;
      for (const pane of node.tabs) {
        if (!isPane(pane) || panes.has(pane)) return;
        panes.add(pane);
      }
      return { tabs: node.tabs };
    }
    if ((node.axis !== 'row' && node.axis !== 'column') || !Number.isFinite(node.ratio)) return;
    const first = visit(node.first, depth + 1);
    const second = visit(node.second, depth + 1);
    if (first && second) return { axis: node.axis, first, second, ratio: clamp(node.ratio) };
  };
  const tree = visit(value, 0);
  if (panes.size === workspacePanes.length) return tree;
}

function splitTreeToGrid(tree: SplitTree): GridModel {
  const leaves: { x: number; y: number; w: number; h: number; tabs: WorkspacePane[] }[] = [];
  const walk = (node: SplitTree, x: number, y: number, w: number, h: number) => {
    if ('tabs' in node) { leaves.push({ x, y, w, h, tabs: node.tabs }); return; }
    if (node.axis === 'row') {
      walk(node.first, x, y, w * node.ratio, h);
      walk(node.second, x + w * node.ratio, y, w * (1 - node.ratio), h);
    } else {
      walk(node.first, x, y, w, h * node.ratio);
      walk(node.second, x, y + h * node.ratio, w, h * (1 - node.ratio));
    }
  };
  walk(tree, 0, 0, 1, 1);

  const rowStarts = [...new Set(leaves.map((l) => Math.round(l.y * 1000) / 1000))].sort((a, b) => a - b);
  const rowMap = new Map(rowStarts.map((y, idx) => [y, Math.min(2, idx)]));
  const rowWeights: number[] = [0.55, 0.45, 0.3];
  const rowColWeights: number[][] = [[], [], []];
  const cells: GridCell[] = [];
  const buckets: typeof leaves[] = [[], [], []];
  for (const leaf of leaves) {
    const r = rowMap.get(Math.round(leaf.y * 1000) / 1000) ?? 2;
    buckets[r].push(leaf);
  }
  for (let r = 0; r < 3; r++) {
    const rowLeaves = buckets[r].sort((a, b) => a.x - b.x);
    if (!rowLeaves.length) continue;
    rowWeights[r] = Math.max(MIN_RATIO, rowLeaves[0].h);
    const merged = rowLeaves.slice(0, 3);
    if (rowLeaves.length > 3) {
      merged[2] = { ...merged[2], tabs: [...merged[2].tabs, ...rowLeaves.slice(3).flatMap((l) => l.tabs)] };
    }
    merged.forEach((leaf, c) => {
      cells.push({ row: r, col: c, rowSpan: 1, colSpan: 1, tabs: leaf.tabs });
      rowColWeights[r].push(Math.max(MIN_RATIO, leaf.w));
    });
  }
  return normalizeGrid({ rowWeights, rowColWeights, cells });
}

function parseGrid(value: unknown): GridModel | undefined {
  if (!value || typeof value !== 'object') return;
  const raw = value as Partial<GridModel>;
  if (!Array.isArray(raw.rowWeights) || (raw.rowWeights.length < 3 || raw.rowWeights.length > GRID_LIMIT) || !raw.rowWeights.every((n) => Number.isFinite(n) && n > 0)) return;
  if (!Array.isArray(raw.rowColWeights) || raw.rowColWeights.length !== raw.rowWeights.length) return;
  if (!Array.isArray(raw.cells) || !raw.cells.length) return;
  const seen = new Set<WorkspacePane>();
  const cells: GridCell[] = [];
  for (const cell of raw.cells) {
    if (!cell || typeof cell !== 'object') return;
    if (!Number.isInteger(cell.row) || cell.row < 0 || cell.row >= GRID_LIMIT) return;
    if (!Number.isInteger(cell.col) || cell.col < 0 || cell.col >= GRID_LIMIT) return;
    if (!Number.isInteger(cell.rowSpan) || cell.rowSpan < 1 || cell.row + cell.rowSpan > GRID_LIMIT) return;
    if (!Number.isInteger(cell.colSpan) || cell.colSpan < 1 || cell.col + cell.colSpan > GRID_LIMIT) return;
    if (!Array.isArray(cell.tabs) || !cell.tabs.length) return;
    const tabs: WorkspacePane[] = [];
    for (const pane of cell.tabs) {
      if (!isPane(pane) || seen.has(pane)) return;
      seen.add(pane);
      tabs.push(pane);
    }
    cells.push({ row: cell.row, col: cell.col, rowSpan: cell.rowSpan, colSpan: cell.colSpan, tabs });
  }
  if (!workspacePanes.every((pane) => seen.has(pane))) return;
  const rowColWeights: number[][] = [[], [], []];
  for (let r = 0; r < raw.rowWeights.length; r++) {
    const arr = raw.rowColWeights[r];
    if (!Array.isArray(arr) || !arr.every((n) => Number.isFinite(n) && n > 0)) return;
    rowColWeights[r] = [...arr];
  }
  return {
    rowWeights: [...raw.rowWeights],
    rowColWeights,
    cells,
  };
}

function parseLayout(value: unknown): Layout | undefined {
  const parsed = value as Partial<Layout> | null;
  const tree = parsed?.tree;
  if (!parsed || (parsed.version !== 1 && parsed.version !== 2 && parsed.version !== 3 && parsed.version !== 4)) return;
  if (!tree || (tree.axis !== 'row' && tree.axis !== 'column')
    || !((tree.first === 'chat' && tree.second === 'overview') || (tree.first === 'overview' && tree.second === 'chat'))
    || !Number.isFinite(tree.ratio)) return;
  const edge: DockEdge = tree.axis === 'row'
    ? (tree.first === 'overview' ? 'left' : 'right')
    : (tree.first === 'overview' ? 'top' : 'bottom');
  const ratio = clamp(tree.ratio, 0.15, 0.75);
  const tools = parsed.tools
    ? { dock: readToolDock(parsed.tools.dock), split: parsed.tools.split === true, order: readToolOrder(parsed.tools.order) }
    : undefined;

  if (parsed.version === 4) {
    const grid = parseGrid(parsed.grid);
    if (!grid) return;
    return { version: 4, tree: { ...tree, ratio }, ...(tools && { tools }), grid };
  }
  if (parsed.version === 3) {
    const splitTree = parseSplitTree(parsed.splitTree);
    if (!splitTree) return;
    return { version: 4, tree: { ...tree, ratio }, ...(tools && { tools }), grid: splitTreeToGrid(splitTree) };
  }
  return {
    version: 4,
    tree: { ...tree, ratio },
    ...(tools && { tools }),
    grid: gridForOverview(edge, ratio, tools?.order, tools?.split),
  };
}

export function readLayout(value: string | null): Layout {
  try { return parseLayout(JSON.parse(value ?? 'null')) ?? defaultLayout; }
  catch { return defaultLayout; }
}

export function readNamedLayouts(value: string | null): { name: string; layout: Layout }[] {
  try {
    const entries = JSON.parse(value ?? 'null');
    if (!Array.isArray(entries)) return [];
    const seen = new Set<string>();
    return entries.flatMap((entry) => {
      const name = typeof entry?.name === 'string' ? entry.name.trim() : '';
      const layout = parseLayout(entry?.layout);
      if (!name || name.length > 60 || !layout || seen.has(name)) return [];
      seen.add(name);
      return [{ name, layout }];
    });
  } catch { return []; }
}

function normalizeWeights(weights: number[]): number[] {
  const sum = weights.reduce((acc, w) => acc + Math.max(0.01, w), 0);
  return weights.map((w) => Math.max(0.01, w) / sum);
}

function normalizeGrid(grid: GridModel): GridModel {
  const usedRows = [...new Set(grid.cells.map((c) => c.row))].sort((a, b) => a - b);
  const rowRemap = new Map(usedRows.map((r, i) => [r, i]));
  const rowWeights: number[] = Array.from({ length: Math.max(3, usedRows.length) }, () => 1 / Math.max(3, usedRows.length));
  usedRows.forEach((oldRow, newRow) => { rowWeights[newRow] = grid.rowWeights[oldRow] || 0.33; });
  const cells = grid.cells.map((c) => {
    const row = rowRemap.get(c.row) ?? 0;
    const maxSpan = GRID_LIMIT - row;
    return { ...c, row, rowSpan: Math.min(c.rowSpan, maxSpan) };
  });
  const rowColWeights: number[][] = Array.from({ length: rowWeights.length }, () => []);
  for (let r = 0; r < rowWeights.length; r++) {
    // Columns a cell from an earlier row still occupies here are already spoken for. Numbering the
    // cells that start in this row from zero regardless would put one in the same column as the
    // spanning cell, and the grid would draw the two on top of each other.
    const taken = new Set(cells.filter((c) => c.row < r && c.row + c.rowSpan > r).map((c) => c.col));
    const starting = cells.filter((c) => c.row === r).sort((a, b) => a.col - b.col);
    let col = 0;
    for (const c of starting) {
      while (taken.has(col)) col += 1;
      c.col = col;
      col += 1;
    }
    const inRow = cells.filter((c) => c.row <= r && c.row + c.rowSpan > r).sort((a, b) => a.col - b.col);
    const oldRow = usedRows[r];
    const prev = oldRow !== undefined ? (grid.rowColWeights[oldRow] ?? []) : [];
    rowColWeights[r] = inRow.length
      ? normalizeWeights(inRow.map((_, i) => prev[i] ?? 1 / inRow.length))
      : [1];
  }
  return { rowWeights, rowColWeights, cells };
}

export type ComputedCell = {
  row: number;
  col: number;
  tabs: WorkspacePane[];
  x: number;
  y: number;
  w: number;
  h: number;
};

export type ColDivider = {
  row: number;
  index: number;
  leftPane: WorkspacePane;
  rightPane: WorkspacePane;
  ratio: number;
  span: number;
  x: number;
  y: number;
  h: number;
};

export type RowDivider = {
  row: number;
  topPane: WorkspacePane;
  bottomPane: WorkspacePane;
  ratio: number;
  span: number;
  x: number;
  y: number;
  w: number;
};

export type ComputedGrid = {
  cells: ComputedCell[];
  colDividers: ColDivider[];
  rowDividers: RowDivider[];
};

/** Every stored cell crossing row `r`, in column order: the order its weights are stored in. */
function storedRowCells(grid: GridModel, r: number): GridCell[] {
  return grid.cells.filter((c) => c.row <= r && c.row + c.rowSpan > r).sort((a, b) => a.col - b.col);
}

/** The stored weight of `cell` in row `r`, found by its place among all the row's cells. */
function storedWeight(grid: GridModel, r: number, cell: GridCell): number | undefined {
  const all = storedRowCells(grid, r);
  const idx = all.findIndex((c) => c.row === cell.row && c.col === cell.col);
  return idx >= 0 ? grid.rowColWeights[r]?.[idx] ?? 1 / all.length : undefined;
}

export function computeGridLayout(grid: GridModel, open: ReadonlySet<WorkspacePane>, maxCols = GRID_LIMIT): ComputedGrid {
  let visible = grid.cells
    .map((c) => ({ ...c, tabs: c.tabs.filter((t) => open.has(t)) }))
    .filter((c) => c.tabs.length > 0);
  if (!visible.length) return { cells: [], colDividers: [], rowDividers: [] };

  // Closing or moving a neighbor must not leave a spanning pane covering the next row.
  for (const cell of visible) {
    const hasNeighbor = (row: number) => visible.some((other) => other !== cell && other.row <= row && other.row + other.rowSpan > row);
    while (cell.rowSpan > 1 && !hasNeighbor(cell.row)) { cell.row++; cell.rowSpan--; }
    while (cell.rowSpan > 1 && !hasNeighbor(cell.row + cell.rowSpan - 1)) cell.rowSpan--;
  }

  // A multi-row cell is drawn as a reservation against one side of every row it covers, so it has
  // a shape only while it stays on that same side the whole way down: one that is leftmost in one
  // row and rightmost in another, or hemmed in between two cells, would be drawn in two places at
  // once and overlap them. Saved layouts can hold either (an older build wrote them, and a drag
  // can produce them), so those are drawn in their own row instead.
  const spanSide = new Map<GridCell, 'left' | 'right'>();
  // One pass per possible collapse, plus the pass that confirms nothing more collapses.
  for (let pass = 0; pass <= visible.length; pass++) {
    spanSide.clear();
    const rows = [...new Set(visible.map((c) => c.row))];
    const colsCovering = (r: number) => visible.filter((c) => c.row <= r && c.row + c.rowSpan > r).map((c) => c.col);
    let collapsed = false;
    for (const cell of visible) {
      if (cell.rowSpan <= 1) continue;
      const covered = rows.filter((r) => r >= cell.row && r < cell.row + cell.rowSpan);
      if (covered.every((r) => cell.col === Math.min(...colsCovering(r)))) spanSide.set(cell, 'left');
      else if (covered.every((r) => cell.col === Math.max(...colsCovering(r)))) spanSide.set(cell, 'right');
      else { cell.rowSpan = 1; collapsed = true; break; }
    }
    if (!collapsed) break;
  }

  // Compact columns for narrower desktop viewports without mutating persisted layout.
  if (maxCols < GRID_LIMIT) {
    const compacted: GridCell[] = [];
    // Over the rows that actually hold a cell, not the stored weight count: trimming a span above
    // can move a cell past the last stored row, and walking the weights would drop it from view.
    for (const r of [...new Set(visible.map((c) => c.row))].sort((a, b) => a - b)) {
      const spanningAbove = compacted.filter((c) => c.row < r && c.row + c.rowSpan > r).length;
      const slots = Math.max(1, maxCols - spanningAbove);
      const rowCells = visible.filter((c) => c.row === r).sort((a, b) => a.col - b.col);
      if (rowCells.length <= slots) {
        compacted.push(...rowCells);
      } else {
        compacted.push(...rowCells.slice(0, slots));
        const extra = rowCells.slice(slots);
        const last = compacted[compacted.length - 1];
        last.tabs = [...last.tabs, ...extra.flatMap((c) => c.tabs)];
      }
    }
    visible = compacted;
  }

  const activeRows = [...new Set(visible.map((c) => c.row))].sort((a, b) => a - b);
  const rawHeights = normalizeWeights(activeRows.map((r) => grid.rowWeights[r] || 0.33));
  const minH = activeRows.length > 1 ? MIN_RATIO : 1;
  const clampedHeights = normalizeWeights(rawHeights.map((h) => Math.max(minH, h)));
  const rowY = new Map<number, { y: number; h: number }>();
  let curY = 0;
  activeRows.forEach((r, idx) => {
    const h = idx === activeRows.length - 1 ? 100 - curY : clampedHeights[idx] * 100;
    rowY.set(r, { y: curY, h });
    curY += h;
  });

  // Determine x-intervals for cells spanning multiple active rows.
  const spanningWidths = new Map<GridCell, { side: 'left' | 'right'; widthPct: number }>();
  for (const cell of visible) {
    const spannedActive = activeRows.filter((r) => r >= cell.row && r < cell.row + cell.rowSpan);
    if (spannedActive.length > 1) {
      const rowCells = visible.filter((c) => c.row <= cell.row && c.row + c.rowSpan > cell.row).sort((a, b) => a.col - b.col);
      const idx = rowCells.indexOf(cell);
      const weights = normalizeWeights(rowCells.map((c) => storedWeight(grid, cell.row, c) ?? 1 / rowCells.length));
      const widthPct = Math.max(MIN_RATIO, Math.min(1 - MIN_RATIO, weights[idx] ?? 0.3)) * 100;
      spanningWidths.set(cell, { side: spanSide.get(cell) ?? (idx === 0 ? 'left' : 'right'), widthPct });
    }
  }

  for (const r of activeRows) {
    const covering = visible.filter((c) => c.row <= r && c.row + c.rowSpan > r);
    const spans = covering.filter((c) => spanningWidths.has(c));
    const reserved = spans.reduce((sum, c) => sum + spanningWidths.get(c)!.widthPct, 0);
    const available = covering.some((c) => !spanningWidths.has(c)) ? 100 * (1 - MIN_RATIO) : 100;
    if (reserved > available) for (const cell of spans) spanningWidths.get(cell)!.widthPct *= available / reserved;
  }

  const computedCells: ComputedCell[] = [];
  const colDividers: ColDivider[] = [];
  const seenSpanDividers = new Set<GridCell>();

  for (const r of activeRows) {
    const rowBounds = rowY.get(r)!;
    const rowCells = visible.filter((c) => c.row <= r && c.row + c.rowSpan > r).sort((a, b) => a.col - b.col);
    const spannedInRow = rowCells.filter((c) => spanningWidths.has(c));
    const localCells = rowCells.filter((c) => !spanningWidths.has(c));

    let leftOffset = 0;
    let rightReserved = 0;
    for (const sc of spannedInRow) {
      const info = spanningWidths.get(sc)!;
      if (info.side === 'left') leftOffset += info.widthPct;
      else rightReserved += info.widthPct;
    }
    const availW = Math.max(0, 100 - leftOffset - rightReserved);
    // Scale the shown cells to the full width first, then apply the minimum: hidden or stale cells
    // can hold most of a row's stored weight, and clamping the raw weights made every shown cell
    // equal, so the divider seemed stuck.
    const localWeights = localCells.length
      ? normalizeWeights(normalizeWeights(localCells.map((c) => storedWeight(grid, r, c) ?? 1 / rowCells.length))
        .map((w) => Math.max(localCells.length > 1 ? MIN_RATIO : 1, w)))
      : [];

    // Placed in three runs, not one: a right-hand multi-row cell is anchored to the right edge, so
    // it keeps the same column in every row it covers. Advancing from the left instead would, in a
    // row with no cells of its own, slide it inward over the cells below it.
    const rowRects: { cell: GridCell; x: number; w: number }[] = [];
    let curX = 0;
    for (const cell of spannedInRow.filter((c) => spanningWidths.get(c)?.side === 'left')) {
      const w = spanningWidths.get(cell)!.widthPct;
      rowRects.push({ cell, x: curX, w });
      curX += w;
    }
    curX = leftOffset;
    localCells.forEach((cell, index) => {
      const w = localWeights[index] * availW;
      rowRects.push({ cell, x: curX, w });
      curX += w;
    });
    curX = 100 - rightReserved;
    for (const cell of spannedInRow.filter((c) => spanningWidths.get(c)?.side === 'right')) {
      const w = spanningWidths.get(cell)!.widthPct;
      rowRects.push({ cell, x: curX, w });
      curX += w;
    }

    // Fix rounding drift on last cell in row. A multi-row cell keeps the width it reserves in
    // every row it covers, so widening it here would push it over the cells beside it in those
    // other rows; the few tenths of a percent are left as a gap instead.
    if (rowRects.length) {
      const last = rowRects[rowRects.length - 1];
      if (!spanningWidths.has(last.cell)) last.w = 100 - last.x;
    }

    for (const { cell, x, w } of rowRects) {
      if (cell.row === r) {
        const spannedActive = activeRows.filter((ar) => ar >= cell.row && ar < cell.row + cell.rowSpan);
        const totalH = spannedActive.reduce((sum, ar) => sum + (rowY.get(ar)?.h ?? 0), 0);
        computedCells.push({ row: cell.row, col: cell.col, tabs: cell.tabs, x, y: rowBounds.y, w, h: totalH });
      }
    }

    for (let i = 0; i < rowRects.length - 1; i++) {
      const left = rowRects[i];
      const right = rowRects[i + 1];
      const spanCell = spanningWidths.has(left.cell) ? left.cell : spanningWidths.has(right.cell) ? right.cell : null;
      if (spanCell && seenSpanDividers.has(spanCell)) continue;
      let divY = rowBounds.y;
      let divH = rowBounds.h;
      if (spanCell) {
        seenSpanDividers.add(spanCell);
        const spannedActive = activeRows.filter((ar) => ar >= spanCell.row && ar < spanCell.row + spanCell.rowSpan);
        divY = rowY.get(spannedActive[0])!.y;
        divH = spannedActive.reduce((sum, ar) => sum + (rowY.get(ar)?.h ?? 0), 0);
      }
      colDividers.push({
        row: r,
        index: i,
        leftPane: left.cell.tabs[0],
        rightPane: right.cell.tabs[0],
        ratio: left.w / (left.w + right.w),
        span: left.w + right.w,
        x: right.x,
        y: divY,
        h: divH,
      });
    }
  }

  const rowDividers: RowDivider[] = [];
  for (let i = 0; i < activeRows.length - 1; i++) {
    const topR = activeRows[i];
    const botR = activeRows[i + 1];
    const topBounds = rowY.get(topR)!;
    const botBounds = rowY.get(botR)!;
    const topCells = computedCells.filter((c) => c.row === topR);
    const botCells = computedCells.filter((c) => c.row === botR);
    // Span horizontal divider across cells that do not cross the row boundary.
    const spannedThrough = visible.filter((c) => c.row <= topR && c.row + c.rowSpan > botR);
    let leftX = 0;
    let rightX = 100;
    for (const sc of spannedThrough) {
      const info = spanningWidths.get(sc);
      if (info?.side === 'left') leftX = Math.max(leftX, info.widthPct);
      if (info?.side === 'right') rightX = Math.min(rightX, 100 - info.widthPct);
    }
    if (rightX > leftX && topCells.length && botCells.length) {
      rowDividers.push({
        row: i,
        topPane: topCells[0].tabs[0],
        bottomPane: botCells[0].tabs[0],
        ratio: topBounds.h / (topBounds.h + botBounds.h),
        span: topBounds.h + botBounds.h,
        x: leftX,
        y: botBounds.y,
        w: rightX - leftX,
      });
    }
  }

  return { cells: computedCells, colDividers, rowDividers };
}

/**
 * Resizes the two cells either side of a column divider. `between` names the divider by the panes
 * it separates, as drawn; a bare index counts every stored cell in the row (older callers). The
 * minimum is the on-screen minimum, scaled to the share of the row the shown cells hold.
 */
export function resizeGridColumn(grid: GridModel, row: number, between: number | { left: WorkspacePane; right: WorkspacePane; open?: ReadonlySet<WorkspacePane> }, nextPairRatio: number): GridModel {
  const rowCells = storedRowCells(grid, row);
  const leftIndex = typeof between === 'number' ? between : rowCells.findIndex((c) => c.tabs.includes(between.left));
  const rightIndex = typeof between === 'number' ? between + 1 : rowCells.findIndex((c) => c.tabs.includes(between.right));
  if (leftIndex < 0 || rightIndex < 0 || leftIndex === rightIndex || leftIndex >= rowCells.length || rightIndex >= rowCells.length) return grid;
  const dividerIndex = leftIndex;
  const weights = normalizeWeights(rowCells.map((_, i) => grid.rowColWeights[row]?.[i] ?? 1 / rowCells.length));
  const pairSum = weights[leftIndex] + weights[rightIndex];
  const open = typeof between === 'number' ? undefined : between.open;
  const shownShare = open ? rowCells.reduce((sum, c, i) => (c.tabs.some((t) => open.has(t)) ? sum + weights[i] : sum), 0) || pairSum : 1;
  const minSide = Math.min(MIN_RATIO * shownShare, pairSum * 0.45);
  const clampedLeft = Math.max(minSide, Math.min(pairSum - minSide, nextPairRatio * pairSum));
  const nextWeights = [...weights];
  nextWeights[leftIndex] = clampedLeft;
  nextWeights[rightIndex] = pairSum - clampedLeft;

  const rowColWeights = grid.rowColWeights.map((weights) => [...weights]);
  rowColWeights[row] = nextWeights;

  // Keep any multi-row spanning cell's width synchronized across its spanned rows.
  for (const idx of [dividerIndex, rightIndex]) {
    const cell = rowCells[idx];
    if (cell.rowSpan > 1) {
      const targetW = nextWeights[idx];
      for (let r = cell.row; r < cell.row + cell.rowSpan; r++) {
        if (r === row) continue;
        const otherCells = grid.cells.filter((c) => c.row <= r && c.row + c.rowSpan > r).sort((a, b) => a.col - b.col);
        const otherIdx = otherCells.indexOf(cell);
        if (otherIdx >= 0 && otherCells.length > 1) {
          const ow = normalizeWeights(otherCells.map((_, i) => rowColWeights[r]?.[i] ?? 1 / otherCells.length));
          const rem = 1 - targetW;
          const otherSum = ow.reduce((s, w, i) => (i === otherIdx ? s : s + w), 0) || 1;
          rowColWeights[r] = ow.map((w, i) => (i === otherIdx ? targetW : (w / otherSum) * rem));
        }
      }
    }
  }
  return { ...grid, rowColWeights };
}

export function resizeGridRow(grid: GridModel, activeRowIndex: number, nextPairRatio: number): GridModel {
  const activeRows = [...new Set(grid.cells.map((c) => c.row))].sort((a, b) => a - b);
  if (activeRowIndex < 0 || activeRowIndex >= activeRows.length - 1) return grid;
  const r1 = activeRows[activeRowIndex];
  const r2 = activeRows[activeRowIndex + 1];
  const weights = normalizeWeights(activeRows.map((r) => grid.rowWeights[r] || 0.33));
  const pairSum = weights[activeRowIndex] + weights[activeRowIndex + 1];
  const minSide = Math.min(MIN_RATIO, pairSum * 0.45);
  const clampedTop = Math.max(minSide, Math.min(pairSum - minSide, nextPairRatio * pairSum));
  const rowWeights: number[] = [...grid.rowWeights];
  activeRows.forEach((r, idx) => { rowWeights[r] = weights[idx]; });
  rowWeights[r1] = clampedTop;
  rowWeights[r2] = pairSum - clampedTop;
  return { ...grid, rowWeights };
}

/**
 * Gives `from`'s place in the grid to `to`, so a pane swapped for another keeps its cell and size.
 * Any other cell holding `to` loses it first, so the pane is never listed twice.
 */
export function renamePane(layout: Layout, from: WorkspacePane, to: WorkspacePane): Layout {
  if (from === to || !layout.grid.cells.some((cell) => cell.tabs.includes(from))) return layout;
  const rename = (tabs: WorkspacePane[]) => tabs.filter((tab) => tab !== to).map((tab) => (tab === from ? to : tab));
  const cells = layout.grid.cells.map((cell) => ({ ...cell, tabs: rename(cell.tabs) })).filter((cell) => cell.tabs.length > 0);
  return { ...layout, grid: { ...layout.grid, cells } };
}

/**
 * Moves `pane` beside, into or in place of `target`. `open` lists the panes on screen: the grid
 * keeps a closed pane's cell so it reopens where it was, but at the grid limit those cells give up
 * their room, so a drop at a pane's side always docks there instead of joining its tab group.
 */
export function movePane(layout: Layout, pane: WorkspacePane, target: WorkspacePane, placement: Placement, open?: ReadonlySet<WorkspacePane>): Layout {
  if (pane === target) return layout;
  const grid: GridModel = {
    rowWeights: [...layout.grid.rowWeights],
    rowColWeights: layout.grid.rowColWeights.map((row) => [...row]),
    cells: layout.grid.cells.map((c) => ({ ...c, tabs: [...c.tabs] })),
  };

  if (placement === 'swap') {
    const srcCell = grid.cells.find((c) => c.tabs.includes(pane));
    const dstCell = grid.cells.find((c) => c.tabs.includes(target));
    if (!srcCell || !dstCell) return layout;
    if (srcCell === dstCell) {
      const i = srcCell.tabs.indexOf(pane);
      const j = srcCell.tabs.indexOf(target);
      [srcCell.tabs[i], srcCell.tabs[j]] = [srcCell.tabs[j], srcCell.tabs[i]];
    } else {
      srcCell.tabs[srcCell.tabs.indexOf(pane)] = target;
      dstCell.tabs[dstCell.tabs.indexOf(target)] = pane;
    }
    return { ...layout, version: 4, grid };
  }

  // Remove pane from source cell.
  const srcIdx = grid.cells.findIndex((c) => c.tabs.includes(pane));
  if (srcIdx < 0) return layout;
  grid.cells[srcIdx].tabs = grid.cells[srcIdx].tabs.filter((t) => t !== pane);
  if (grid.cells[srcIdx].tabs.length === 0) grid.cells.splice(srcIdx, 1);

  const targetCell = grid.cells.find((c) => c.tabs.includes(target));
  if (!targetCell) return layout;
  const forgetClosed = () => {
    // The core panes always keep a cell: a saved layout without one is thrown away on load.
    if (open) grid.cells = grid.cells.filter((c) => c === targetCell || c.tabs.some((t) => open.has(t) || isCorePane(t)));
  };

  if (placement === 'tab') {
    targetCell.tabs.push(pane);
    return { ...layout, version: 4, grid: normalizeGrid(grid) };
  }

  if (placement === 'left' || placement === 'right') {
    const rowCells = () => grid.cells.filter((c) => c.row === targetCell.row);
    if (rowCells().length >= GRID_LIMIT) forgetClosed();
    if (rowCells().length >= GRID_LIMIT) {
      // At the grid limit: group into target cell if row is full.
      targetCell.tabs.push(pane);
      return { ...layout, version: 4, grid: normalizeGrid(grid) };
    }
    const insertCol = placement === 'left' ? targetCell.col : targetCell.col + 1;
    for (const c of grid.cells) {
      if (c.row === targetCell.row && c.col >= insertCol) c.col += 1;
    }
    grid.cells.push({ row: targetCell.row, col: insertCol, rowSpan: 1, colSpan: 1, tabs: [pane] });
    return { ...layout, version: 4, grid: normalizeGrid(grid) };
  }

  // placement === 'top' || 'bottom'
  const usedRows = () => new Set(grid.cells.map((c) => c.row)).size;
  if (usedRows() >= GRID_LIMIT) forgetClosed();
  if (usedRows() >= GRID_LIMIT) {
    targetCell.tabs.push(pane);
    return { ...layout, version: 4, grid: normalizeGrid(grid) };
  }
  const targetRow = targetCell.row;
  const insertRow = placement === 'top' ? targetRow : targetRow + 1;
  // A neighbour keeps its full height over the new row only while it stays against one side of
  // the row: the grid draws a multi-row cell as a reservation on the left or the right, so a
  // spanning cell between two others has no shape it can be given. The rest move down instead.
  const covering = grid.cells.filter((c) => c.row <= targetRow && c.row + c.rowSpan > targetRow);
  const cols = covering.map((c) => c.col);
  const atSide = (c: GridCell) => c.col === Math.min(...cols) || c.col === Math.max(...cols);
  for (const c of grid.cells) {
    if (c === targetCell) {
      // The target gives up the room the new cell takes in its own column. One that reaches
      // past the new row is shortened to stop there; stretching it over the new row instead
      // would leave the two sharing a column, which is no place to put anything.
      if (placement === 'top') c.row += 1;
      else if (c.row + c.rowSpan > insertRow) c.rowSpan = insertRow - c.row;
      continue;
    }
    if (covering.includes(c) && (atSide(c) || c.row + c.rowSpan > insertRow)) c.rowSpan += 1;
    else if (c.row >= insertRow) c.row += 1;
    else if (c.row + c.rowSpan > insertRow) c.rowSpan += 1;
  }
  grid.cells.push({ row: insertRow, col: targetCell.col, rowSpan: 1, colSpan: targetCell.colSpan, tabs: [pane] });
  return { ...layout, version: 4, grid: normalizeGrid(grid) };
}

/** Cells covering a grid row, left to right: the order of that row's column weights. */
function rowCells(grid: GridModel, row: number): GridCell[] {
  return grid.cells.filter((cell) => cell.row <= row && cell.row + cell.rowSpan > row).sort((a, b) => a.col - b.col);
}

/** Places `pane` beside `target` and gives the two equal halves of the target's old width. */
function besideAsEqual(layout: Layout, pane: WorkspacePane, target: WorkspacePane, side: 'left' | 'right' = 'right'): Layout {
  const before = layout.grid.cells.find((cell) => cell.tabs.includes(target));
  const moved = movePane(layout, pane, target, side);
  const cell = moved.grid.cells.find((item) => item.tabs.includes(pane));
  if (!before || !cell || cell.tabs.length !== 1 || cell.row !== before.row) return moved;
  const index = rowCells(layout.grid, before.row).findIndex((item) => item.tabs.includes(target));
  const old = layout.grid.rowColWeights[before.row] ?? [];
  if (index < 0 || old.length !== rowCells(layout.grid, before.row).length || rowCells(moved.grid, cell.row).length !== old.length + 1) return moved;
  const half = old[index] / 2;
  const weights = [...old.slice(0, index), half, half, ...old.slice(index + 1)];
  return { ...moved, grid: { ...moved.grid, rowColWeights: moved.grid.rowColWeights.map((row, i) => (i === cell.row ? normalizeWeights(weights) : row)) } };
}

/** Register resource instances once; moving a view never creates its resource. */
export function ensurePanes(layout: Layout, panes: readonly WorkspacePane[]): Layout {
  const missing = panes.filter((pane) => isPane(pane) && !layout.grid.cells.some((cell) => cell.tabs.includes(pane)));
  if (!missing.length) return layout;
  const grid = { ...layout.grid, cells: layout.grid.cells.map((cell) => ({ ...cell, tabs: [...cell.tabs] })) };
  for (const pane of missing) {
    const anchor = grid.cells.find((cell) => cell.tabs.includes(pane.startsWith('file:') ? 'file' : 'terminal')) ?? grid.cells[0];
    anchor.tabs.push(pane);
  }
  let next = { ...layout, grid };
  const opened = new Set(panes.filter((pane) => !missing.includes(pane)));
  for (const pane of missing) {
    // Another chat opens beside the main chat (or the last chat pane), so two agents read side by side.
    if (pane.startsWith('chat:')) {
      next = besideAsEqual(next, pane, [...opened].filter((tab) => tab.startsWith('chat:')).at(-1) ?? 'chat');
      opened.add(pane);
      continue;
    }
    const terminalGroup = pane.startsWith('terminal:') ? next.grid.cells.find((cell) => cell.tabs.some((tab) => opened.has(tab) && (tab === 'terminal' || tab.startsWith('terminal:')))) : undefined;
    if (terminalGroup) {
      next = movePane(next, pane, terminalGroup.tabs.find((tab) => opened.has(tab))!, 'tab');
      opened.add(pane);
      continue;
    }
    const cells = next.grid.cells.filter((cell) => cell.tabs.some((tab) => opened.has(tab)) && !cell.tabs.includes('chat') && !cell.tabs.includes('overview'));
    const last = cells.sort((a, b) => a.row - b.row || a.col - b.col).at(-1);
    const target = last?.tabs.find((tab) => opened.has(tab)) ?? 'chat';
    const columns = last ? cells.filter((cell) => cell.row === last.row).length : 0;
    next = movePane(next, pane, target, last && columns < 2 ? 'right' : 'bottom');
    opened.add(pane);
  }
  return next;
}

export interface PinnedPaneTarget {
  chatId: string;
  workspace?: string;
  label: string;
}

export const PINNED_PANES_KEY = 'noyce-pinned-panes';

/** Reads persisted pinned pane targets; drops malformed entries cleanly. */
export function readPinnedPanes(raw: string | null | undefined): Record<string, PinnedPaneTarget> {
  if (!raw) return {};
  try {
    const parsed = JSON.parse(raw) as Record<string, unknown>;
    if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) return {};
    const out: Record<string, PinnedPaneTarget> = {};
    for (const [key, val] of Object.entries(parsed)) {
      if (!val || typeof val !== 'object') continue;
      const item = val as Partial<PinnedPaneTarget>;
      if (typeof item.chatId === 'string' && item.chatId && typeof item.label === 'string' && item.label) {
        out[key] = {
          chatId: item.chatId,
          ...(typeof item.workspace === 'string' && item.workspace ? { workspace: item.workspace } : {}),
          label: item.label,
        };
      }
    }
    return out;
  } catch {
    return {};
  }
}

/** Toggles whether a pane stays pinned to its repository/chat or follows the active chat. */
export function togglePanePin(
  current: Record<string, PinnedPaneTarget>,
  pane: string,
  target: PinnedPaneTarget,
): Record<string, PinnedPaneTarget> {
  const next = { ...current };
  if (next[pane]) {
    delete next[pane];
  } else {
    next[pane] = target;
  }
  return next;
}

/** Resolves the effective `{ chatId, workspace, pinned }` target for a pane. */
export function resolvePaneTarget(
  pane: string,
  activeChatId: string,
  activeWorkspace: string | undefined,
  pinned: Record<string, PinnedPaneTarget>,
): { chatId: string; workspace?: string; pinned: boolean; label?: string } {
  const entry = pinned[pane];
  if (entry) {
    return { chatId: entry.chatId, workspace: entry.workspace, pinned: true, label: entry.label };
  }
  return { chatId: activeChatId, workspace: activeWorkspace, pinned: false };
}
