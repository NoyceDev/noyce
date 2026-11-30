export type DockEdge = 'left' | 'right' | 'top' | 'bottom';
type Pane = 'chat' | 'overview';
type Split = { axis: 'row' | 'column'; first: Pane; second: Pane; ratio: number };
export type ToolLayout = { dock: DockEdge; split: boolean; order: ToolName[] };
type Layout = { version: 1 | 2; tree: Split; tools?: ToolLayout };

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
  if ((parsed?.version !== 1 && parsed?.version !== 2) || (tree?.axis !== 'row' && tree?.axis !== 'column')
    || !((tree.first === 'chat' && tree.second === 'overview') || (tree.first === 'overview' && tree.second === 'chat'))
    || !Number.isFinite(tree.ratio)) return;
  const layout = dockOverview(tree.axis === 'row' ? (tree.first === 'overview' ? 'left' : 'right') : (tree.first === 'overview' ? 'top' : 'bottom'), tree.ratio);
  if (parsed.version === 1) return layout;
  const tools = parsed.tools;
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
