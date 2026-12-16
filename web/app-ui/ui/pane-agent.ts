import type { WorkspacePane } from './workspace-layout';

/** Workspace actions an agent asks for through `noyce_workspace` (they share the browser queue). */
export const paneAgentActions = ['panes', 'pane_open', 'pane_split'] as const;
export type PaneAgentAction = (typeof paneAgentActions)[number];
/** The panes an agent may name. Chat panes, plugins and the rest stay with the user. */
export type AgentPaneName = 'browser' | 'terminal' | 'diff' | 'files' | 'overview' | 'git';
export type PaneAgentRequest = { id: string; action: PaneAgentAction; pane?: AgentPaneName; url?: string; path?: string; ratio?: number };

export function isPaneAgentRequest(request: { action?: unknown } | null | undefined): request is PaneAgentRequest {
  return !!request && (paneAgentActions as readonly unknown[]).includes(request.action);
}

/** One pane as the window shows it: its share of the workspace in percent and its size in pixels. */
export type ObservedPane = { pane: string; kind: string; title: string; active: boolean; x: number; y: number; w: number; h: number; width: number; height: number };

const round = (n: number) => Math.round(n * 10) / 10;

/** The agent-facing kind of a workspace pane id ("browser:3f…" is a browser). */
export function paneKind(pane: string): string {
  if (pane.startsWith('file:') || pane === 'file') return 'files';
  const head = pane.split(':')[0];
  return head;
}

/**
 * Reads the layout from the page itself, so an agent gets what the person sees rather than what
 * the layout model meant to draw. Hidden and zero-sized panes (inactive tabs, a closed browser)
 * are left out.
 */
export function observePanes(root: HTMLElement, title: (pane: string) => string, active: (pane: string) => boolean): { width: number; height: number; panes: ObservedPane[] } {
  const box = root.getBoundingClientRect();
  const seen = new Set<string>();
  const panes: ObservedPane[] = [];
  for (const el of root.querySelectorAll<HTMLElement>('[data-pane]')) {
    const pane = el.dataset.pane ?? '';
    if (!pane || seen.has(pane) || el.hidden || el.dataset.inactive === 'true') continue;
    const style = getComputedStyle(el);
    if (style.display === 'none' || style.visibility === 'hidden') continue;
    const rect = el.getBoundingClientRect();
    if (rect.width < 1 || rect.height < 1 || !box.width || !box.height) continue;
    seen.add(pane);
    panes.push({
      pane, kind: paneKind(pane), title: title(pane), active: active(pane),
      x: round(((rect.left - box.left) / box.width) * 100), y: round(((rect.top - box.top) / box.height) * 100),
      w: round((rect.width / box.width) * 100), h: round((rect.height / box.height) * 100),
      width: Math.round(rect.width), height: Math.round(rect.height),
    });
  }
  panes.sort((a, b) => a.y - b.y || a.x - b.x);
  return { width: Math.round(box.width), height: Math.round(box.height), panes };
}

/** The open workspace pane an agent means by `name`, if one is open. */
export function resolveAgentPane(name: AgentPaneName, open: readonly WorkspacePane[], preferred: { browser?: string; file?: string | null }): WorkspacePane | null {
  if (name === 'browser') {
    const pane: WorkspacePane | undefined = preferred.browser && open.includes(`browser:${preferred.browser}`) ? `browser:${preferred.browser}` : open.find((p) => p.startsWith('browser:'));
    return pane ?? null;
  }
  if (name === 'files') {
    const pane: WorkspacePane | undefined = preferred.file && open.includes(`file:${preferred.file}`) ? `file:${preferred.file}` : open.find((p) => p.startsWith('file:'));
    return pane ?? null;
  }
  const fixed: Record<Exclude<AgentPaneName, 'browser' | 'files'>, WorkspacePane> = { terminal: 'terminal', diff: 'diff', overview: 'overview', git: 'git' };
  const pane = fixed[name];
  return open.includes(pane) ? pane : null;
}

type ColSplit = { row: number; leftPane: WorkspacePane; rightPane: WorkspacePane; open?: ReadonlySet<WorkspacePane> };
type RowSplit = { row: number; topPane: WorkspacePane; bottomPane: WorkspacePane };
export type SplitPlan =
  | { kind: 'column'; divider: ColSplit; next: number }
  | { kind: 'row'; divider: RowSplit; next: number }
  | null;

/**
 * Which divider to move so `pane` takes `ratio` of the split it shares with a neighbour. `next`
 * is the left (or top) side's share, as the divider controls take it. Columns come first: a pane
 * beside another is what "split" means on a wide window.
 */
export function planSplit(pane: WorkspacePane, ratio: number, cols: readonly ColSplit[], rows: readonly RowSplit[]): SplitPlan {
  const share = Math.min(0.8, Math.max(0.2, ratio));
  const col = cols.find((d) => d.leftPane === pane) ?? cols.find((d) => d.rightPane === pane);
  if (col) return { kind: 'column', divider: col, next: col.leftPane === pane ? share : 1 - share };
  const row = rows.find((d) => d.topPane === pane) ?? rows.find((d) => d.bottomPane === pane);
  if (row) return { kind: 'row', divider: row, next: row.topPane === pane ? share : 1 - share };
  return null;
}
