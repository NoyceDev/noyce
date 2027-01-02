// The agent graph's data, layout and keyboard moves, kept free of React so tests can drive them.
// The daemon's `agent_graph` command builds the big-picture graph from stored history
// (crates/daemon/src/agent_graph.rs); this file lays it out left to right in columns (task, chat,
// sessions/workers, subagents/permissions/results/computer use), decides which cards and edges are on screen,
// and moves the keyboard focus.

export type GraphStatus = 'working' | 'needs_you' | 'error' | 'done';
export type GraphKind = 'task' | 'chat' | 'session' | 'permission' | 'subagent' | 'worker' | 'computer_use' | 'result' | 'more';
export type GraphEdgeKind = 'flow' | 'handoff' | 'spawned' | 'waiting';
export type GraphLink = { kind: 'open_chat' | 'open_graph' | 'approve' | 'open_diff' | 'open_url'; label: string; target: string };
export type CostTrust = 'exact' | 'estimated' | 'api' | 'unknown';

export type SessionStats = {
  turns: number;
  tools: number;
  skills: number;
  mcp: number;
  files_changed: number;
  /** Shell commands ran too: they may have changed more. */
  files_at_least?: boolean;
  duration_ms?: number;
  cost_usd?: number;
  cost_trust: CostTrust;
  error_count: number;
};

/** How a call ended when it did not simply work, in the words shown next to it. */
export const CALL_OUTCOME = {
  stopped: 'Stopped by you', failed: 'Failed', refused: 'Not allowed', not_answered: 'No answer', partial: 'Not all steps ran',
} as const;
export type CallOutcome = keyof typeof CALL_OUTCOME;

/** One `noyce_desktop` call. The daemon never sends text the agent typed. */
export type DesktopCall = { at: string; title: string; detail: string; outcome?: CallOutcome };

/** What one use of the computer did, counted by the daemon as the calls came in. */
export type ComputerUse = {
  calls: number;
  duration_ms: number;
  /** Absent for a chat from before Noyce kept count, whose history does not say what the calls did: an unknown count is not 0. */
  actions?: { looked: number; acted: number; pictures: number; opened: number; steps: number };
  stopped: boolean;
  list: DesktopCall[];
  hidden_calls: number;
};

export type SessionStep = {
  id: string;
  kind: 'tool' | 'skill' | 'mcp';
  title: string;
  subtitle: string;
  status: GraphStatus;
  started_at?: string;
  input?: string;
  output?: string;
  edits_files: boolean;
};

export type SessionTurn = {
  id: string;
  title: string;
  status: GraphStatus;
  started_at?: string;
  updated_at?: string;
  prompt?: string;
  reply?: string;
  error?: string;
  steps: SessionStep[];
};

export type SessionDetail = {
  session_id: string;
  agent?: string;
  model?: string;
  note?: string;
  hidden_turns: number;
  turns: SessionTurn[];
};

export type GraphNode = {
  branch?: string;
  foldBranch?: string;
  changes?: [string, string][];
  id: string;
  kind: GraphKind;
  title: string;
  subtitle: string;
  status: GraphStatus;
  rank: number;
  parent?: string;
  agent?: string;
  model?: string;
  chat_id?: string;
  session_id?: string;
  started_at?: string;
  updated_at?: string;
  input?: string;
  output?: string;
  note?: string;
  approval_id?: string;
  stats?: SessionStats;
  computer_use?: ComputerUse;
  expand?: { key: string; hidden: number; shown: number };
  links?: GraphLink[];
};

export type GraphEdge = { from: string; to: string; kind: GraphEdgeKind; at?: string; reason?: string };

export type AgentGraph = {
  scope: 'chat' | 'all';
  revision: string;
  generated_at?: string;
  nodes: GraphNode[];
  edges: GraphEdge[];
  counts: Record<string, number>;
  truncated: boolean;
  more_chats: number;
  expand_step: number;
};

const KINDS: GraphKind[] = ['task', 'chat', 'session', 'permission', 'subagent', 'worker', 'computer_use', 'result', 'more'];
const STATUSES: GraphStatus[] = ['working', 'needs_you', 'error', 'done'];
const EDGE_KINDS: GraphEdgeKind[] = ['flow', 'handoff', 'spawned', 'waiting'];
const LINK_KINDS: GraphLink['kind'][] = ['open_chat', 'open_graph', 'approve', 'open_diff', 'open_url'];
const TRUSTS: CostTrust[] = ['exact', 'estimated', 'api', 'unknown'];

const str = (value: unknown): string | undefined => (typeof value === 'string' && value ? value : undefined);
const num = (value: unknown): number => (typeof value === 'number' && Number.isFinite(value) ? value : 0);

function parseStats(raw: unknown): SessionStats | undefined {
  if (!raw || typeof raw !== 'object') return undefined;
  const s = raw as Record<string, unknown>;
  const trust = TRUSTS.includes(s.cost_trust as CostTrust) ? s.cost_trust as CostTrust : 'unknown';
  return {
    turns: num(s.turns),
    tools: num(s.tools),
    skills: num(s.skills),
    mcp: num(s.mcp),
    files_changed: num(s.files_changed),
    files_at_least: s.files_at_least === true,
    duration_ms: typeof s.duration_ms === 'number' && Number.isFinite(s.duration_ms) ? s.duration_ms : undefined,
    cost_usd: typeof s.cost_usd === 'number' && Number.isFinite(s.cost_usd) ? s.cost_usd : undefined,
    cost_trust: trust,
    error_count: num(s.error_count),
  };
}

function parseComputerUse(raw: unknown): ComputerUse | undefined {
  if (!raw || typeof raw !== 'object') return undefined;
  const u = raw as Record<string, unknown>;
  const a = u.actions && typeof u.actions === 'object' ? u.actions as Record<string, unknown> : undefined;
  return {
    calls: num(u.calls),
    duration_ms: num(u.duration_ms),
    actions: a && { looked: num(a.looked), acted: num(a.acted), pictures: num(a.pictures), opened: num(a.opened), steps: num(a.steps) },
    stopped: u.stopped === true,
    list: (Array.isArray(u.list) ? u.list : []).flatMap((c: Record<string, unknown>) => str(c?.at) && str(c.title)
      ? [{ at: String(c.at), title: String(c.title), detail: str(c.detail) ?? '', outcome: typeof c.outcome === 'string' && Object.hasOwn(CALL_OUTCOME, c.outcome) ? c.outcome as CallOutcome : undefined }] : []),
    hidden_calls: num(u.hidden_calls),
  };
}

/** Reads the daemon's answer, dropping anything malformed rather than trusting it. */
export function parseGraph(reply: Record<string, unknown>): AgentGraph {
  const nodes: GraphNode[] = [];
  const seen = new Set<string>();
  for (const raw of Array.isArray(reply.nodes) ? reply.nodes : []) {
    const n = raw as Record<string, unknown>;
    const id = str(n.id);
    const kind = n.kind as GraphKind;
    if (!id || seen.has(id) || !KINDS.includes(kind)) continue;
    seen.add(id);
    const expand = n.expand as Record<string, unknown> | undefined;
    nodes.push({
      id, kind,
      changes: Array.isArray(n.changes) ? n.changes.filter((v): v is [string, string] => Array.isArray(v) && typeof v[0] === 'string' && typeof v[1] === 'string') : [],
      title: str(n.title) ?? '',
      subtitle: str(n.subtitle) ?? '',
      status: STATUSES.includes(n.status as GraphStatus) ? n.status as GraphStatus : 'done',
      rank: Number.isFinite(n.rank) ? Math.max(0, Math.min(8, Number(n.rank))) : 0,
      parent: str(n.parent), agent: str(n.agent), model: str(n.model), chat_id: str(n.chat_id),
      session_id: str(n.session_id),
      started_at: str(n.started_at), updated_at: str(n.updated_at),
      input: str(n.input), output: str(n.output), note: str(n.note), approval_id: str(n.approval_id),
      stats: parseStats(n.stats),
      computer_use: kind === 'computer_use' ? parseComputerUse(n.computer_use) : undefined,
      expand: expand && str(expand.key) ? { key: String(expand.key), hidden: Number(expand.hidden) || 0, shown: Number(expand.shown) || 0 } : undefined,
      links: (Array.isArray(n.links) ? n.links : []).flatMap((l: Record<string, unknown>) => LINK_KINDS.includes(l?.kind as GraphLink['kind']) && str(l.target) !== undefined
        ? [{ kind: l.kind as GraphLink['kind'], label: str(l.label) ?? '', target: String(l.target) }] : []),
    });
  }
  const edges: GraphEdge[] = [];
  for (const raw of Array.isArray(reply.edges) ? reply.edges : []) {
    const e = raw as Record<string, unknown>;
    if (!seen.has(String(e.from)) || !seen.has(String(e.to)) || !EDGE_KINDS.includes(e.kind as GraphEdgeKind)) continue;
    edges.push({ from: String(e.from), to: String(e.to), kind: e.kind as GraphEdgeKind, at: str(e.at), reason: str(e.reason) });
  }
  return {
    scope: reply.scope === 'all' ? 'all' : 'chat',
    revision: str(reply.revision) ?? '',
    generated_at: str(reply.generated_at),
    nodes, edges,
    counts: (reply.counts && typeof reply.counts === 'object' ? reply.counts : {}) as Record<string, number>,
    truncated: reply.truncated === true,
    more_chats: Number(reply.more_chats) || 0,
    expand_step: Number(reply.expand_step) || 40,
  };
}

/** Reads the daemon's `agent_graph_session` reply for the side panel. */
export function parseSessionDetail(reply: Record<string, unknown>): SessionDetail {
  const turns: SessionTurn[] = [];
  for (const raw of Array.isArray(reply.turns) ? reply.turns : []) {
    const t = raw as Record<string, unknown>;
    const id = str(t.id);
    if (!id) continue;
    const steps: SessionStep[] = [];
    for (const sraw of Array.isArray(t.steps) ? t.steps : []) {
      const s = sraw as Record<string, unknown>;
      const sid = str(s.id);
      if (!sid) continue;
      const skind = s.kind === 'skill' || s.kind === 'mcp' ? s.kind : 'tool';
      steps.push({
        id: sid,
        kind: skind,
        title: str(s.title) ?? '',
        subtitle: str(s.subtitle) ?? '',
        status: STATUSES.includes(s.status as GraphStatus) ? s.status as GraphStatus : 'done',
        started_at: str(s.started_at),
        input: str(s.input),
        output: str(s.output),
        edits_files: s.edits_files === true,
      });
    }
    turns.push({
      id,
      title: str(t.title) ?? '',
      status: STATUSES.includes(t.status as GraphStatus) ? t.status as GraphStatus : 'done',
      started_at: str(t.started_at),
      updated_at: str(t.updated_at),
      prompt: str(t.prompt),
      reply: str(t.reply),
      error: str(t.error),
      steps,
    });
  }
  return {
    session_id: str(reply.session_id) ?? '',
    agent: str(reply.agent),
    model: str(reply.model),
    note: str(reply.note),
    hidden_turns: num(reply.hidden_turns),
    turns,
  };
}

// --- Layout -------------------------------------------------------------------------------------

export const CARD_W = 248;
export const CARD_H = 60;
export const COL_GAP = 72;
export const ROW_GAP = 32;
/** Space between the trees of separate chats in the all-active view. */
export const TREE_GAP = 28;
/** Room left of the session column for the handoff arcs. */
const LEFT_PAD = 56;
const TOP_PAD = 24;

export type Rect = { x: number; y: number; w: number; h: number };
export type Layout = {
  rects: Map<string, Rect>;
  /** Shown nodes in reading order (top to bottom, tree order). */
  order: string[];
  children: Map<string, string[]>;
  width: number;
  height: number;
};

/** Children by parent, in the daemon's order. Nodes whose parent is missing become roots. */
export function childrenOf(nodes: GraphNode[]): { roots: string[]; children: Map<string, string[]> } {
  const ids = new Set(nodes.map((n) => n.id));
  const children = new Map<string, string[]>();
  const roots: string[] = [];
  for (const n of nodes) {
    if (n.parent && ids.has(n.parent) && n.parent !== n.id) {
      const list = children.get(n.parent) ?? [];
      list.push(n.id);
      children.set(n.parent, list);
    } else roots.push(n.id);
  }
  return { roots, children };
}

/**
 * Left-to-right layered tree: the column is the node's rank, each leaf takes the next row and a
 * parent sits level with the middle of its children. `collapsed` hides a node's subtree.
 */
export function layoutGraph(graph: Pick<AgentGraph, 'nodes'>, collapsed: ReadonlySet<string> = new Set()): Layout {
  const byId = new Map(graph.nodes.map((n) => [n.id, n]));
  const { roots, children } = childrenOf(graph.nodes);
  const rects = new Map<string, Rect>();
  const order: string[] = [];
  let cursor = TOP_PAD;
  let maxRank = 0;
  const visiting = new Set<string>();
  const place = (id: string): number => {
    const node = byId.get(id)!;
    visiting.add(id);
    order.push(id);
    maxRank = Math.max(maxRank, node.rank);
    const x = LEFT_PAD + node.rank * (CARD_W + COL_GAP);
    const kids = collapsed.has(id) ? [] : (children.get(id) ?? []).filter((kid) => !visiting.has(kid));
    let y: number;
    if (!kids.length) {
      y = cursor;
      cursor += CARD_H + ROW_GAP;
    } else {
      const ys = kids.map(place);
      y = (ys[0] + ys[ys.length - 1]) / 2;
    }
    rects.set(id, { x, y, w: CARD_W, h: CARD_H });
    return y;
  };
  roots.forEach((root, index) => {
    if (index > 0) cursor += TREE_GAP;
    place(root);
  });
  return {
    rects, order, children,
    width: LEFT_PAD + (maxRank + 1) * (CARD_W + COL_GAP),
    height: cursor + TOP_PAD,
  };
}

/** Nodes whose card touches the view (graph coordinates), with `margin` of slack. */
export function visibleIds(layout: Layout, view: Rect, margin = 120): string[] {
  const left = view.x - margin, right = view.x + view.w + margin, top = view.y - margin, bottom = view.y + view.h + margin;
  const out: string[] = [];
  for (const id of layout.order) {
    const r = layout.rects.get(id)!;
    if (r.x + r.w >= left && r.x <= right && r.y + r.h >= top && r.y <= bottom) out.push(id);
  }
  return out;
}

/** Edges with both ends laid out whose bounding box touches the view. */
export function visibleEdges(layout: Layout, edges: GraphEdge[], view: Rect, margin = 120): GraphEdge[] {
  const left = view.x - margin, right = view.x + view.w + margin, top = view.y - margin, bottom = view.y + view.h + margin;
  return edges.filter((e) => {
    const a = layout.rects.get(e.from), b = layout.rects.get(e.to);
    if (!a || !b) return false;
    const x1 = Math.min(a.x, b.x) - LEFT_PAD, x2 = Math.max(a.x + a.w, b.x + b.w);
    const y1 = Math.min(a.y, b.y), y2 = Math.max(a.y + a.h, b.y + b.h);
    return x2 >= left && x1 <= right && y2 >= top && y1 <= bottom;
  });
}

/** SVG path of an edge: a curve from the right of one card to the left of the next column, or an
 * arc on the left for a handoff between two sessions in the same column. Also the label spot. */
export function edgePath(a: Rect, b: Rect): { d: string; mid: { x: number; y: number } } {
  if (Math.abs(a.x - b.x) < 1) {
    const x = a.x, y1 = a.y + a.h / 2, y2 = b.y + b.h / 2;
    const bend = Math.min(48, 18 + Math.abs(y2 - y1) / 12);
    return { d: `M${x},${y1} C${x - bend},${y1} ${x - bend},${y2} ${x},${y2}`, mid: { x: x - bend * 0.75, y: (y1 + y2) / 2 } };
  }
  const x1 = a.x + a.w, y1 = a.y + a.h / 2, x2 = b.x, y2 = b.y + b.h / 2;
  const dx = Math.max(24, (x2 - x1) / 2);
  return { d: `M${x1},${y1} C${x1 + dx},${y1} ${x2 - dx},${y2} ${x2},${y2}`, mid: { x: (x1 + x2) / 2, y: (y1 + y2) / 2 } };
}

// --- View -------------------------------------------------------------------------------------

export type Transform = { x: number; y: number; scale: number };
export const MIN_SCALE = 0.2;
export const MAX_SCALE = 2;
const clampScale = (s: number) => Math.min(MAX_SCALE, Math.max(MIN_SCALE, s));

/** Scale and offset that fit the whole layout in a view of `w` by `h` pixels (never above 100%). */
export function fitTransform(layout: Pick<Layout, 'width' | 'height'>, w: number, h: number, pad = 24): Transform {
  if (w <= 0 || h <= 0) return { x: 0, y: 0, scale: 1 };
  const scale = clampScale(Math.min(1, (w - pad * 2) / layout.width, (h - pad * 2) / layout.height));
  // At the smallest zoom a very tall graph still overflows: keep its middle (where the chat sits) in view.
  return { scale, x: (w - layout.width * scale) / 2, y: (h - layout.height * scale) / 2 };
}

/** The card to open the graph at: what needs the person, else an error, else the newest work. */
export function focusNode(nodes: GraphNode[]): string | null {
  const leafKinds: GraphKind[] = ['permission', 'subagent', 'worker', 'computer_use', 'result', 'session'];
  const pick = (test: (n: GraphNode) => boolean) => nodes.find(test)?.id ?? null;
  const last = (test: (n: GraphNode) => boolean) => [...nodes].reverse().find(test)?.id ?? null;
  return pick((n) => n.kind === 'permission')
    ?? pick((n) => n.status === 'needs_you' && leafKinds.includes(n.kind))
    ?? last((n) => (n.status === 'error' || (n.stats?.error_count ?? 0) > 0) && leafKinds.includes(n.kind))
    ?? last((n) => n.status === 'working' && leafKinds.includes(n.kind))
    ?? last((n) => n.kind === 'session')
    ?? pick((n) => n.kind === 'chat')
    ?? nodes[0]?.id ?? null;
}

/**
 * The first view: the whole graph when it fits at a readable size, else a readable zoom centred on
 * {@link focusNode}, with the cards that lead to it on the left.
 */
export function initialView(layout: Layout, nodes: GraphNode[], w: number, h: number): { transform: Transform; focus: string | null } {
  const fit = fitTransform(layout, w, h);
  const focus = focusNode(nodes);
  const r = focus ? layout.rects.get(focus) : undefined;
  if (w >= 1000 || fit.scale >= 0.7 || !r) return { transform: fit, focus };
  const scale = w < 700 ? 0.75 : 0.9;
  const cy = r.y + r.h / 2;
  // The focused card near the right edge, so the cards that lead to it fill the view.
  return { transform: { scale, x: Math.min(24, w - 40 - (r.x + r.w) * scale), y: h / 2 - cy * scale }, focus };
}

/** Zooms by `factor` keeping the screen point (`px`, `py`) still. */
export function zoomAt(t: Transform, factor: number, px: number, py: number): Transform {
  const scale = clampScale(t.scale * factor);
  const k = scale / t.scale;
  return { scale, x: px - (px - t.x) * k, y: py - (py - t.y) * k };
}

/** The part of the graph a view of `w` by `h` pixels shows. */
export function viewRect(t: Transform, w: number, h: number): Rect {
  return { x: -t.x / t.scale, y: -t.y / t.scale, w: w / t.scale, h: h / t.scale };
}

/** The smallest move that brings a card fully into view, keeping the zoom. */
export function revealTransform(t: Transform, r: Rect, w: number, h: number, pad = 32): Transform {
  const left = r.x * t.scale + t.x, top = r.y * t.scale + t.y;
  const right = left + r.w * t.scale, bottom = top + r.h * t.scale;
  let x = t.x, y = t.y;
  if (left < pad) x += pad - left; else if (right > w - pad) x -= right - (w - pad);
  if (top < pad) y += pad - top; else if (bottom > h - pad) y -= bottom - (h - pad);
  return { ...t, x, y };
}

// --- Keyboard ---------------------------------------------------------------------------------

/**
 * Where an arrow key moves the focus: Left to the parent, Right to the first child, Up and Down to
 * the nearest card above or below in the same column. Home and End jump to the first or last card.
 */
export function navigate(layout: Layout, nodes: GraphNode[], current: string | null, key: string): string | null {
  if (!layout.order.length) return null;
  if (!current || !layout.rects.has(current)) return layout.order[0];
  const byId = new Map(nodes.map((n) => [n.id, n]));
  const here = layout.rects.get(current)!;
  if (key === 'Home') return layout.order[0];
  if (key === 'End') return layout.order[layout.order.length - 1];
  if (key === 'ArrowLeft') {
    const parent = byId.get(current)?.parent;
    return parent && layout.rects.has(parent) ? parent : current;
  }
  if (key === 'ArrowRight') {
    const kid = (layout.children.get(current) ?? []).find((id) => layout.rects.has(id));
    return kid ?? current;
  }
  if (key === 'ArrowUp' || key === 'ArrowDown') {
    const down = key === 'ArrowDown';
    let best: string | null = null;
    let bestGap = Infinity;
    for (const [id, r] of layout.rects) {
      if (id === current || Math.abs(r.x - here.x) > 1) continue;
      const gap = down ? r.y - here.y : here.y - r.y;
      if (gap > 0 && gap < bestGap) { best = id; bestGap = gap; }
    }
    return best ?? current;
  }
  return current;
}

// --- Words ------------------------------------------------------------------------------------

export const STATUS_LABEL: Record<GraphStatus, string> = { working: 'Working', needs_you: 'Needs you', error: 'Error', done: 'Done' };

export const KIND_LABEL: Record<GraphKind, string> = {
  task: 'Task', chat: 'Chat', session: 'Agent session',
  permission: 'Permission request', subagent: 'Subagent', worker: 'Worker', computer_use: 'Computer use', result: 'Result', more: 'Folded',
};

export const KIND_ICON: Record<GraphKind, string> = {
  task: 'issue', chat: 'chats', session: 'computer',
  permission: 'shield', subagent: 'branch', worker: 'tools', computer_use: 'pointer', result: 'check', more: 'more',
};

/** "Switched at 14:02, limit reached". */
export function handoffLabel(edge: GraphEdge, time: (iso: string) => string): string {
  const parts = [edge.at ? `Switched at ${time(edge.at)}` : 'Switched'];
  if (edge.reason) parts.push(edge.reason);
  return parts.join(', ');
}

/** "Show 3 more subagents": one press adds up to `step` more. */
export function moreLabel(node: GraphNode, step: number): string {
  const n = Math.min(step, node.expand?.hidden ?? 0);
  const noun = node.title.includes('subagent') ? (n === 1 ? 'subagent' : 'subagents') : (n === 1 ? 'item' : 'items');
  return `Show ${n} more ${noun}`;
}

/** The `expand` map after pressing a folded node. */
export function expandAfter(expand: Record<string, number>, node: GraphNode, step: number): Record<string, number> {
  if (!node.expand) return expand;
  return { ...expand, [node.expand.key]: node.expand.shown + Math.min(step, node.expand.hidden) };
}

/** Compact duration for session cards and side panel. */
export function formatDuration(ms?: number): string {
  if (ms == null || !Number.isFinite(ms) || ms < 0) return '';
  const sec = Math.round(ms / 1000);
  if (sec < 60) return `${sec}s`;
  const min = Math.floor(sec / 60);
  if (min < 60) return `${min}m`;
  const hr = Math.floor(min / 60);
  const rem = min % 60;
  return rem ? `${hr}h ${rem}m` : `${hr}h`;
}

/** "3 files", or "at least 3 files" when shell commands may have changed more. */
export function filesText({ files_changed: n, files_at_least }: SessionStats): string {
  return `${files_at_least ? 'at least ' : ''}${n} ${n === 1 ? 'file' : 'files'}`;
}

/** Compact rolled-up summary for a session or subagent card. */
export function formatStatsLine(stats: SessionStats): string {
  const parts: string[] = [];
  if (stats.turns > 0) parts.push(`${stats.turns} ${stats.turns === 1 ? 'turn' : 'turns'}`);
  if (stats.tools > 0) parts.push(`${stats.tools} ${stats.tools === 1 ? 'tool' : 'tools'}`);
  if (stats.skills > 0) parts.push(`${stats.skills} ${stats.skills === 1 ? 'skill' : 'skills'}`);
  if (stats.mcp > 0) parts.push(`${stats.mcp} MCP`);
  if (stats.files_changed > 0) parts.push(filesText(stats));
  const dur = formatDuration(stats.duration_ms);
  if (dur) parts.push(dur);
  if (stats.cost_usd != null && stats.cost_trust !== 'unknown') {
    // Uncertainty shows as "~" on the number, never as a confidence label.
    const prefix = stats.cost_trust === 'exact' ? '' : '~';
    parts.push(`${prefix}$${stats.cost_usd.toFixed(2)}`);
  }
  return parts.join(' · ');
}

/** "12 calls · 1 app opened · looked 3 times · acted 4 times (9 steps) · 2 pictures", leaving out what the history does not hold. */
export function computerUseText(use: ComputerUse): string {
  const count = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;
  const parts = [count(use.calls, 'call', 'calls')];
  const a = use.actions;
  if (a?.opened) parts.push(`${count(a.opened, 'app', 'apps')} opened`);
  if (a?.looked) parts.push(`looked ${count(a.looked, 'time', 'times')}`);
  if (a?.acted) parts.push(`acted ${count(a.acted, 'time', 'times')}${a.steps ? ` (${count(a.steps, 'step', 'steps')})` : ''}`);
  if (a?.pictures) parts.push(count(a.pictures, 'picture', 'pictures'));
  return parts.join(' · ');
}

/** What needs the person, for the header: "2 need you · 1 error". */
export function summaryLine(nodes: GraphNode[]): string {
  const waiting = nodes.filter((n) => n.kind === 'permission' || (n.status === 'needs_you' && n.kind !== 'chat' && n.kind !== 'task' && n.kind !== 'session')).length;
  const errors = nodes.filter((n) => n.kind !== 'chat' && n.kind !== 'task' && (n.status === 'error' || (n.stats?.error_count ?? 0) > 0)).length;
  const working = nodes.filter((n) => n.status === 'working' && (n.kind === 'session' || n.kind === 'subagent')).length;
  const parts: string[] = [];
  if (waiting) parts.push(`${waiting} ${waiting === 1 ? 'needs' : 'need'} you`);
  if (errors) parts.push(`${errors} ${errors === 1 ? 'error' : 'errors'}`);
  if (working) parts.push(`${working} working`);
  return parts.join(' · ');
}

/** The tree list for narrow widths: every shown node with its depth, in reading order. */
/**
 * Space above a tree row: none for the first, a small gap between siblings, more around a row
 * that is outlined for its status, and the most where a group ends and a shallower row starts.
 */
export type TreeGap = 'none' | 'row' | 'flag' | 'group';

export interface TreeRow { node: GraphNode; depth: number; hasChildren: boolean; gap: TreeGap }

const flagged = (node: GraphNode) => node.status === 'needs_you' || node.status === 'error';

export function treeRows(nodes: GraphNode[], collapsed: ReadonlySet<string> = new Set()): TreeRow[] {
  const byId = new Map(nodes.map((n) => [n.id, n]));
  const { roots, children } = childrenOf(nodes);
  const out: TreeRow[] = [];
  const seen = new Set<string>();
  const walk = (id: string, depth: number) => {
    if (seen.has(id)) return;
    seen.add(id);
    const kids = children.get(id) ?? [];
    const node = byId.get(id)!;
    const prev = out.at(-1);
    const gap: TreeGap = !prev ? 'none'
      : depth < prev.depth ? 'group'
        : flagged(node) || flagged(prev.node) ? 'flag'
          : 'row';
    out.push({ node, depth, hasChildren: kids.length > 0, gap });
    if (!collapsed.has(id)) for (const kid of kids) walk(kid, depth + 1);
  };
  for (const root of roots) walk(root, 0);
  return out;
}

/**
 * How many levels from a lone root form a single chain (a task with one chat). Every tree row
 * shares them, so the tree draws no guide lines for those levels.
 */
export function treeTrunk(nodes: GraphNode[]): number {
  const { roots, children } = childrenOf(nodes);
  if (roots.length !== 1) return 0;
  let depth = 0;
  let id = roots[0];
  for (let kids = children.get(id) ?? []; kids.length === 1; kids = children.get(id) ?? []) {
    depth += 1;
    id = kids[0];
  }
  return depth;
}

/** Labels for the detail panel's input block, by kind. */
export function inputLabel(kind: GraphKind): string {
  if (kind === 'task') return 'What was asked';
  if (kind === 'permission') return 'What it wants to do';
  if (kind === 'subagent' || kind === 'worker') return 'Its task';
  if (kind === 'session') return 'First message';
  return 'Input';
}

export type BranchMode = 'Grouped' | 'Expanded' | 'Hidden';
export type GraphFilters = { worker: BranchMode; subagent: BranchMode; history: boolean };

/** Project sibling branches without changing the original graph or its paging keys. */
export function graphBranches(graph: AgentGraph, filters: GraphFilters, opened: ReadonlySet<string>): AgentGraph {
  const incoming = new Map(graph.edges.filter(e => e.kind === 'handoff' && e.at).map(e => [e.to, e]));
  const originals = new Map(graph.nodes.map(n => [n.id, n]));
  const buckets = new Map<string, GraphNode[]>();
  const removed = new Set<string>();
  const replacements = new Map<string, GraphNode>();
  for (const n of graph.nodes) {
    if (n.id.startsWith('plan:') && filters.worker === 'Hidden') removed.add(n.id);
    const kind = n.kind === 'more' ? 'subagent' : n.kind;
    if (kind !== 'worker' && kind !== 'subagent') continue;
    const key = kind + ':' + n.parent;
    const siblings = buckets.get(key) ?? [];
    siblings.push(n);
    buckets.set(key, siblings);
  }
  for (const [key, siblings] of buckets) {
    const kind = key.startsWith('worker:') ? 'worker' : 'subagent';
    // A plan already provides a named, collapsible group and its own paging control.
    if (siblings[0].parent?.startsWith('plan:')) continue;
    const mode = filters[kind];
    if (mode === 'Expanded') continue;
    const first = siblings.find(n => n.kind !== 'more') ?? siblings[0];
    if (mode === 'Grouped' && opened.has(key)) {
      replacements.set(first.id, { ...first, foldBranch: key });
      continue;
    }
    for (const n of siblings) removed.add(n.id);
    if (mode === 'Hidden') continue;
    const count = siblings.reduce((sum, n) => sum + (n.expand?.hidden ?? 1), 0);
    const states = (['needs_you', 'error', 'working', 'done'] as const).flatMap(status => {
      const total = siblings.reduce((sum, n) => sum + (n.kind === 'more'
        ? (status === 'done' ? n.expand?.hidden ?? 0 : 0)
        : Number(n.status === status)), 0);
      return total ? [{ status, total }] : [];
    });
    const costsKnown = siblings.every(n => n.stats?.cost_usd != null && n.stats.cost_trust !== 'unknown');
    const cost = costsKnown ? ' · ' + (siblings.every(n => n.stats?.cost_trust === 'exact') ? '' : '~') + '$' +
      siblings.reduce((sum, n) => sum + (n.stats?.cost_usd ?? 0), 0).toFixed(2) : '';
    const subtitle = states.map(s => s.total + ' ' + STATUS_LABEL[s.status].toLowerCase()).join(' · ') + cost;
    replacements.set(first.id, { id: first.id, parent: first.parent, rank: first.rank, kind, branch: key,
      title: count + ' ' + kind + (count === 1 ? '' : 's'), subtitle: subtitle || 'Expand', status: states[0]?.status ?? 'done' });
  }
  const { children } = childrenOf(graph.nodes);
  for (const id of removed) {
    for (const child of children.get(id) ?? []) {
      replacements.delete(child);
      removed.add(child);
    }
  }
  const nodes = graph.nodes.filter(n => !removed.has(n.id) || replacements.has(n.id)).map(n => {
    const row = replacements.get(n.id) ?? n;
    const handoff = incoming.get(n.id);
    const from = handoff && originals.get(handoff.from);
    if (handoff?.at && from && n.kind === 'session') {
      const entry: [string, string] = [handoff.at, from.title + ' → ' + n.title];
      return { ...row, changes: [entry, ...(row.changes ?? [])] };
    }
    return row;
  });
  const visible = new Set(nodes.map(n => n.id));
  return { ...graph, nodes, edges: graph.edges.filter(e => visible.has(e.from) && visible.has(e.to)) };
}
