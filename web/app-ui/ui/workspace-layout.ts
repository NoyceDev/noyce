export type DockEdge = 'left' | 'right' | 'top' | 'bottom';
type Pane = 'chat' | 'overview';
type Split = { axis: 'row' | 'column'; first: Pane; second: Pane; ratio: number };
export type ToolLayout = { dock: DockEdge; split: boolean; order: ToolName[] };
type Layout = { version: 1 | 2 | 3; tree: Split; tools?: ToolLayout; splitTree?: SplitTree };

export function readToolDock(value: unknown): DockEdge {
  return value === 'left' || value === 'top' || value === 'bottom' ? value : 'right';
}

export function dockOverview(edge: DockEdge, ratio: number): Layout {
  const leading = edge === 'left' || edge === 'top';
  return {
    version: 1,
    tree: {
      axis: edge === 'left' || edge === 'right' ? 'row' : 'column',
      first: leading ? 'overview' : 'chat',
      second: leading ? 'chat' : 'overview',
      ratio: Math.max(0.15, Math.min(0.75, ratio)),
    },
  };
}

export const defaultLayout = dockOverview('right', 0.3);

function parseLayout(value: unknown): Layout | undefined {
  const parsed = value as Layout | null;
  const tree = parsed?.tree;
  if ((parsed?.version !== 1 && parsed?.version !== 2 && parsed?.version !== 3) || (tree?.axis !== 'row' && tree?.axis !== 'column')
    || !((tree.first === 'chat' && tree.second === 'overview') || (tree.first === 'overview' && tree.second === 'chat'))
    || !Number.isFinite(tree.ratio)) return;
  const layout = dockOverview(tree.axis === 'row' ? (tree.first === 'overview' ? 'left' : 'right') : (tree.first === 'overview' ? 'top' : 'bottom'), tree.ratio);
  if (parsed.version === 1) return layout;
  const tools = parsed.tools;
  const splitTree = parsed.version === 3 ? parseSplitTree(parsed.splitTree) : undefined;
  if (parsed.version === 3 && !splitTree) return;
  if (splitTree) return {
    ...layout, version: 3,
    ...(tools && { tools: { dock: readToolDock(tools.dock), split: tools.split === true, order: readToolOrder(tools.order) } }),
    splitTree,
  };
  return {
    ...layout, version: 2,
    tools: { dock: readToolDock(tools?.dock), split: tools?.split === true, order: readToolOrder(tools?.order) },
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

export const toolNames = ['file', 'diff', 'terminal'] as const;
export type ToolName = typeof toolNames[number];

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

export type WorkspacePane = Pane | ToolName;
export type SplitTree = { tabs: WorkspacePane[] } | {
  axis: 'row' | 'column';
  first: SplitTree;
  second: SplitTree;
  ratio: number;
};

export const workspacePanes = ['chat', 'overview', ...toolNames] as const;

function parseSplitTree(value: unknown): SplitTree | undefined {
  const panes = new Set<WorkspacePane>();
  const visit = (input: unknown, depth: number): SplitTree | undefined => {
    if (!input || typeof input !== 'object' || depth >= workspacePanes.length) return;
    const node = input as SplitTree;
    if ('tabs' in node) {
      if (!Array.isArray(node.tabs) || !node.tabs.length || node.tabs.length > workspacePanes.length) return;
      for (const pane of node.tabs) {
        if (!workspacePanes.includes(pane) || panes.has(pane)) return;
        panes.add(pane);
      }
      return { tabs: node.tabs };
    }
    if ((node.axis !== 'row' && node.axis !== 'column') || !Number.isFinite(node.ratio)) return;
    const first = visit(node.first, depth + 1);
    const second = visit(node.second, depth + 1);
    if (first && second) return { axis: node.axis, first, second, ratio: Math.max(0.15, Math.min(0.85, node.ratio)) };
  };
  const tree = visit(value, 0);
  if (panes.size === workspacePanes.length) return tree;
}

function splitAt(target: SplitTree, pane: SplitTree, edge: DockEdge, size: number): SplitTree {
  const leading = edge === 'top' || edge === 'left';
  return {
    axis: edge === 'top' || edge === 'bottom' ? 'column' : 'row',
    first: leading ? pane : target,
    second: leading ? target : pane,
    ratio: leading ? size : 1 - size,
  };
}

function legacyTree(layout: Layout): SplitTree {
  const tools = layout.tools;
  const order = tools?.order ?? readToolOrder(null);
  const group: SplitTree = tools?.split
    ? { axis: 'column', first: { tabs: order.slice(0, 1) }, second: {
      axis: 'column', first: { tabs: order.slice(1, 2) }, second: { tabs: order.slice(2) }, ratio: 0.5,
    }, ratio: 1 / 3 }
    : { tabs: order };
  const chat = splitAt({ tabs: ['chat'] }, group, tools?.dock ?? 'right', 0.4);
  const { axis, first, ratio } = layout.tree;
  const leading = first === 'overview';
  const edge = axis === 'row' ? (leading ? 'left' : 'right') : (leading ? 'top' : 'bottom');
  return splitAt(chat, { tabs: ['overview'] }, edge, ratio);
}

export function movePane(layout: Layout, pane: WorkspacePane, target: WorkspacePane, placement: DockEdge | 'tab'): Layout {
  if (pane === target) return layout;
  const remove = (node: SplitTree): SplitTree | undefined => {
    if ('tabs' in node) {
      const tabs = node.tabs.filter((tab) => tab !== pane);
      return tabs.length ? { tabs } : undefined;
    }
    const first = remove(node.first);
    const second = remove(node.second);
    return first && second ? { ...node, first, second } : first ?? second;
  };
  const insert = (node: SplitTree): SplitTree => {
    if (!('tabs' in node)) return { ...node, first: insert(node.first), second: insert(node.second) };
    if (!node.tabs.includes(target)) return node;
    return placement === 'tab' ? { tabs: [...node.tabs, pane] } : splitAt(node, { tabs: [pane] }, placement, 0.4);
  };
  const remaining = remove(layout.splitTree ?? legacyTree(layout));
  return remaining ? { ...layout, version: 3, splitTree: insert(remaining) } : layout;
}

export function resizePaneSplit(node: SplitTree, first: WorkspacePane, second: WorkspacePane, ratio: number): SplitTree {
  if ('tabs' in node) return node;
  if (containsPane(node.first, first) && containsPane(node.second, second)) {
    return { ...node, ratio: Math.max(0.15, Math.min(0.85, ratio)) };
  }
  return containsPane(node.first, first)
    ? { ...node, first: resizePaneSplit(node.first, first, second, ratio) }
    : { ...node, second: resizePaneSplit(node.second, first, second, ratio) };
}

function containsPane(node: SplitTree, pane: WorkspacePane): boolean {
  return 'tabs' in node ? node.tabs.includes(pane) : containsPane(node.first, pane) || containsPane(node.second, pane);
}

export function firstPane(node: SplitTree): WorkspacePane {
  return 'tabs' in node ? node.tabs[0] : firstPane(node.first);
}

export function visibleSplitTree(node: SplitTree, open: ReadonlySet<WorkspacePane>): SplitTree | undefined {
  if ('tabs' in node) {
    const tabs = node.tabs.filter((tab) => open.has(tab));
    return tabs.length ? { tabs } : undefined;
  }
  const first = visibleSplitTree(node.first, open);
  const second = visibleSplitTree(node.second, open);
  return first && second ? { ...node, first, second } : first ?? second;
}
