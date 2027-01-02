// The Agent graph pane (`graph:<chatId>`, or `graph:all` for every active chat): big-picture
// cards left to right (task, chat, agent sessions/workers, subagents/permissions/results/computer use), built
// by the daemon's `agent_graph` command from stored history. Pan by dragging, zoom with the wheel
// or the buttons, move between cards with the arrow keys and press Enter for details. Clicking a
// session or subagent opens a side panel listing its turns and steps. Narrow panes show the same
// graph as an indented list.
import { Select, SelectOption } from './Select';
import { useCallback, useEffect, useMemo, useRef, useState, type CSSProperties, type ReactNode } from 'react';
import type { Source } from '../data/source';
import { useDataChanged } from '../data/changes';
import { Icon } from './Icon';
import { EmptyState } from './Primitives';
import { LoadError } from './Skeleton';
import { agentName, ago, money } from './format';
import {
  graphBranches, type GraphFilters, type BranchMode, CALL_OUTCOME, CARD_H, KIND_ICON, KIND_LABEL, STATUS_LABEL, computerUseText, edgePath, expandAfter, filesText, fitTransform, formatDuration, formatStatsLine, handoffLabel,
  inputLabel, layoutGraph, moreLabel, parseGraph, parseSessionDetail, revealTransform, summaryLine, treeRows, treeTrunk,
  initialView, navigate, viewRect, visibleEdges, visibleIds, zoomAt,
  type AgentGraph, type GraphLink, type GraphNode, type GraphStatus, type SessionDetail, type SessionTurn, type Transform,
} from './agent-graph';

const POLL_MS = 4000;
/** Below this pane width the graph shows as a list. */
const NARROW = 620;

const reason = (e: unknown) => (e instanceof Error && e.message ? e.message : 'No answer from Noyce.');
const clock = (iso: string) => {
  const t = new Date(iso);
  return Number.isFinite(t.getTime()) ? t.toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' }) : '';
};
const fullTime = (iso?: string) => {
  if (!iso) return '';
  const t = new Date(iso);
  return Number.isFinite(t.getTime()) ? t.toLocaleString([], { weekday: 'short', month: 'short', day: 'numeric', hour: 'numeric', minute: '2-digit' }) : '';
};
const domId = (paneId: string, id: string) => `ag-${paneId}-${id}`.replace(/[^a-zA-Z0-9_-]/g, '_');

function StatusMark({ status, errorCount = 0 }: { status: GraphStatus; errorCount?: number }) {
  const err = status !== 'error' && errorCount > 0
    ? <span className="ag-badge danger">{errorCount} {errorCount === 1 ? 'error' : 'errors'}</span>
    : null;
  if (status === 'working') return <>{err}<span className="ag-working" title="Working"><span className="ag-pulse" aria-hidden="true" /><span className="sr-only">Working</span></span></>;
  if (status === 'done') return err;
  return <>{err}<span className={`ag-badge ${status === 'error' ? 'danger' : 'attention'}`}>{STATUS_LABEL[status]}</span></>;
}

type Props = {
  source: Source;
  /** A chat id, or `all` for every active chat. */
  target: string;
  /** The chat's title, for the header while loading. */
  title?: string;
  paneId: string;
  position?: CSSProperties;
  layoutControl?: ReactNode;
  onClose: () => void;
  onOpenChat: (id: string) => void;
  onOpenGraph: (id: string) => void;
  onOpenDiff: (chatId: string) => void;
  onToast: (message: string) => void;
};

/** Loads the graph and keeps it fresh while the pane is open; unchanged graphs cost one stamp check. */
function useAgentGraph(source: Source, target: string, expand: Record<string, number>) {
  const [graph, setGraph] = useState<AgentGraph | null>(null);
  const [error, setError] = useState('');
  const [loading, setLoading] = useState(true);
  const revision = useRef('');
  const load = useCallback(async (force: boolean) => {
    const request: Record<string, unknown> = target === 'all' ? { type: 'agent_graph', scope: 'all-active' } : { type: 'agent_graph', session_id: target };
    if (Object.keys(expand).length) request.expand = expand;
    if (!force && revision.current) request.revision = revision.current;
    try {
      const reply = await source.command(request, 'agent_graph', 30000);
      if (reply.unchanged === true) { setError(''); return; }
      const next = parseGraph(reply);
      revision.current = next.revision;
      setGraph(next);
      setError('');
    } catch (e) {
      setError(reason(e));
    } finally {
      setLoading(false);
    }
  }, [source, target, expand]);
  useEffect(() => {
    let alive = true;
    revision.current = '';
    setLoading(true);
    void load(true);
    const timer = window.setInterval(() => {
      if (alive && document.visibilityState === 'visible') void load(false);
    }, POLL_MS);
    return () => { alive = false; window.clearInterval(timer); };
  }, [load]);
  // A chat deleted or answered anywhere leaves or updates the graph at once.
  useDataChanged(source, ['graph', 'chats', 'approvals', 'workers'], () => void load(true), 300);
  // New agent messages: a cheap stamp check, which redraws only when the graph changed.
  useDataChanged(source, ['messages'], () => void load(false), 1000);
  // Computer use: each call an agent makes, and a stop, shows on its card.
  useDataChanged(source, ['desktop'], () => void load(false), 500);
  return { graph, error, loading, reload: () => load(true) };
}

export function AgentGraphPane({ source, target, title, paneId, position, layoutControl, onClose, onOpenChat, onOpenGraph, onOpenDiff, onToast }: Props) {
  const [expand, setExpand] = useState<Record<string, number>>({});
  const { graph: raw, error, loading, reload } = useAgentGraph(source, target, expand);
  const [filters, setFilters] = useState<GraphFilters>(() => {
    const defaults: GraphFilters = { worker: 'Grouped', subagent: 'Grouped', history: true };
    try {
      const saved = JSON.parse(localStorage.getItem('noyce-graph-filters') || '{}');
      for (const key of ['worker', 'subagent'] as const) {
        if (['Hidden', 'Grouped', 'Expanded'].includes(saved[key])) defaults[key] = saved[key];
      }
      defaults.history = saved.history !== false;
    } catch { /* Storage is optional. */ }
    return defaults;
  });
  const [opened, setOpened] = useState<Set<string>>(() => new Set());
  const graph = useMemo(() => raw && graphBranches(raw, filters, opened), [raw, filters, opened]);
  const [collapsed, setCollapsed] = useState<Set<string>>(() => new Set());
  const [selected, setSelected] = useState<string | null>(null);
  const [focused, setFocused] = useState<string | null>(null);
  const [busy, setBusy] = useState('');
  const canvas = useRef<HTMLDivElement>(null);
  const shell = useRef<HTMLElement>(null);
  const [size, setSize] = useState({ w: 0, h: 0, pane: 1000 });
  const [transform, setTransform] = useState<Transform>({ x: 0, y: 0, scale: 1 });
  const fitted = useRef(false);

  // Use the full graph so collapsing or filtering a branch cannot change the dates.
  const graphClock = useMemo(() => {
    let first = Infinity, last = -Infinity;
    const include = (iso?: string) => {
      if (!iso) return;
      const ms = Date.parse(iso);
      if (!Number.isFinite(ms)) return;
      first = Math.min(first, ms);
      last = Math.max(last, ms);
    };
    for (const node of raw?.nodes ?? []) {
      include(node.started_at);
      if (node.kind !== 'permission') include(node.updated_at);
      node.changes?.forEach(([at]) => include(at));
    }
    raw?.edges.forEach(edge => include(edge.at));
    return last - first > 86_400_000 ? fullTime : clock;
  }, [raw]);
  const nodes = useMemo(() => graph?.nodes ?? [], [graph]);
  const byId = useMemo(() => new Map(nodes.map((n) => [n.id, n])), [nodes]);
  const layout = useMemo(() => layoutGraph({ nodes }, collapsed), [nodes, collapsed]);
  const narrow = size.pane > 0 && size.pane < NARROW;

  useEffect(() => {
    const el = shell.current;
    if (!el || typeof ResizeObserver === 'undefined') return;
    const observe = () => {
      const box = canvas.current?.getBoundingClientRect();
      setSize({ w: box?.width ?? 0, h: box?.height ?? 0, pane: el.getBoundingClientRect().width });
    };
    const ro = new ResizeObserver(observe);
    ro.observe(el);
    if (canvas.current) ro.observe(canvas.current);
    observe();
    return () => ro.disconnect();
  }, [narrow, graph !== null, nodes.length > 0]); // eslint-disable-line react-hooks/exhaustive-deps

  // Fit once the first graph and the canvas size are known.
  useEffect(() => {
    if (fitted.current || !graph || !size.w || !size.h || narrow) return;
    fitted.current = true;
    const first = initialView(layout, nodes, size.w, size.h);
    setTransform(first.transform);
    setFocused(first.focus);
  }, [graph, size.w, size.h, layout, nodes, narrow]);
  useEffect(() => { fitted.current = false; setSelected(null); setFocused(null); setExpand({}); }, [target]);

  // The details panel narrows the canvas: keep the chosen card in view beside it.
  useEffect(() => {
    const r = selected ? layout.rects.get(selected) : undefined;
    if (r && size.w) setTransform((t) => revealTransform(t, r, size.w, size.h));
  }, [selected, size.w, size.h]); // eslint-disable-line react-hooks/exhaustive-deps
  const fit = () => setTransform(fitTransform(layout, size.w, size.h));
  const zoomBy = (factor: number) => setTransform((t) => zoomAt(t, factor, size.w / 2, size.h / 2));
  const actualSize = () => setTransform((t) => zoomAt(t, 1 / t.scale, size.w / 2, size.h / 2));

  // Wheel zooms at the pointer; a trackpad's two-finger scroll pans.
  useEffect(() => {
    const el = canvas.current;
    if (!el) return;
    const onWheel = (event: WheelEvent) => {
      event.preventDefault();
      const box = el.getBoundingClientRect();
      const mouseWheel = event.ctrlKey || event.metaKey || (event.deltaX === 0 && Math.abs(event.deltaY) >= 40);
      if (mouseWheel && !event.shiftKey) setTransform((t) => zoomAt(t, Math.exp(-event.deltaY * 0.0015), event.clientX - box.left, event.clientY - box.top));
      else setTransform((t) => ({ ...t, x: t.x - (event.shiftKey ? event.deltaY : event.deltaX), y: t.y - (event.shiftKey ? 0 : event.deltaY) }));
    };
    el.addEventListener('wheel', onWheel, { passive: false });
    return () => el.removeEventListener('wheel', onWheel);
  }, [narrow, graph]);

  // Drag the background to pan.
  const drag = useRef<{ x: number; y: number; tx: number; ty: number; moved: boolean } | null>(null);
  const frame = useRef(0);
  const onPointerDown = (event: React.PointerEvent<HTMLDivElement>) => {
    if (event.button !== 0 || (event.target as HTMLElement).closest('.ag-node, .ag-collapse')) return;
    drag.current = { x: event.clientX, y: event.clientY, tx: transform.x, ty: transform.y, moved: false };
    event.currentTarget.setPointerCapture(event.pointerId);
  };
  const onPointerMove = (event: React.PointerEvent<HTMLDivElement>) => {
    const d = drag.current;
    if (!d) return;
    const dx = event.clientX - d.x, dy = event.clientY - d.y;
    if (Math.abs(dx) + Math.abs(dy) > 3) d.moved = true;
    cancelAnimationFrame(frame.current);
    frame.current = requestAnimationFrame(() => setTransform((t) => ({ ...t, x: d.tx + dx, y: d.ty + dy })));
  };
  const onPointerUp = (event: React.PointerEvent<HTMLDivElement>) => {
    drag.current = null;
    if (event.currentTarget.hasPointerCapture(event.pointerId)) event.currentTarget.releasePointerCapture(event.pointerId);
  };

  const reveal = (id: string) => {
    const r = layout.rects.get(id);
    if (r) setTransform((t) => revealTransform(t, r, size.w, size.h));
  };
  const filter = (next: GraphFilters) => {
    setFilters(next);
    try { localStorage.setItem('noyce-graph-filters', JSON.stringify(next)); } catch { /* Private browsing. */ }
    setOpened(prev => new Set([...prev].filter(key => key.startsWith('worker:') ? next.worker === filters.worker : next.subagent === filters.subagent)));
    fitted.current = false;
    setSelected(null);
    setFocused(null);
  };
  // Restore expanded categories when the first page arrives or new branches appear.
  useEffect(() => {
    if (!raw) return;
    const additions: Record<string, number> = {};
    for (const n of raw.nodes) {
      if (!n.expand) continue;
      const { key, shown, hidden } = n.expand;
      const mode = filters[key.startsWith('plan:') ? 'worker' : 'subagent'];
      if (mode === 'Expanded' && (expand[key] ?? 0) < shown + hidden) additions[key] = shown + hidden;
    }
    if (Object.keys(additions).length) setExpand(prev => ({ ...prev, ...additions }));
  }, [raw, filters, expand]);
  const branch = (key: string) => {
    fitted.current = false;
    setSelected(null);
    setOpened(prev => {
      const next = new Set(prev);
      if (next.has(key)) next.delete(key); else next.add(key);
      return next;
    });
  };
  const choose = (node: GraphNode) => {
    if (node.branch) { branch(node.branch); return; }
    setFocused(node.id);
    if (node.expand && node.expand.hidden > 0 && graph) { setExpand((e) => expandAfter(e, node, graph.expand_step)); return; }
    if (node.kind === 'worker' && node.chat_id) { onOpenChat(node.chat_id); return; }
    setSelected(node.id);
  };
  const toggle = (id: string) => setCollapsed((set) => {
    const next = new Set(set);
    if (next.has(id)) next.delete(id); else next.add(id);
    return next;
  });
  const onKeyDown = (event: React.KeyboardEvent) => {
    if (['ArrowUp', 'ArrowDown', 'ArrowLeft', 'ArrowRight', 'Home', 'End'].includes(event.key)) {
      event.preventDefault();
      const next = navigate(layout, nodes, focused, event.key);
      if (next) { setFocused(next); reveal(next); }
    } else if ((event.key === 'Enter' || event.key === ' ') && focused) {
      event.preventDefault();
      const node = byId.get(focused);
      if (node) choose(node);
    } else if (event.key === 'Escape' && selected) {
      event.preventDefault();
      event.stopPropagation();
      setSelected(null);
    } else if (event.key === '+' || event.key === '=') { event.preventDefault(); zoomBy(1.2); }
    else if (event.key === '-') { event.preventDefault(); zoomBy(1 / 1.2); }
    else if (event.key === '0') { event.preventDefault(); fit(); }
  };

  const decide = async (node: GraphNode, allow: boolean) => {
    if (!node.approval_id) return;
    setBusy(allow ? 'approve' : 'deny');
    try {
      await source.decide(node.approval_id, allow, false);
      onToast(allow ? 'Approved. The agent carries on.' : 'Denied. The agent was told no.');
      setSelected(null);
      await reload();
    } catch (e) {
      onToast(`Could not send your answer: ${reason(e)} The request may have expired. Check the chat, then try again.`);
    } finally {
      setBusy('');
    }
  };

  const view = viewRect(transform, size.w, size.h);
  const shown = useMemo(() => {
    const ids = new Set(visibleIds(layout, view));
    if (focused && layout.rects.has(focused)) ids.add(focused);
    if (selected && layout.rects.has(selected)) ids.add(selected);
    return [...ids];
  }, [layout, view.x, view.y, view.w, view.h, focused, selected]); // eslint-disable-line react-hooks/exhaustive-deps
  const edges = useMemo(() => (graph ? visibleEdges(layout, graph.edges, view) : []), [graph, layout, view.x, view.y, view.w, view.h]); // eslint-disable-line react-hooks/exhaustive-deps
  const far = transform.scale < 0.45;
  const summary = summaryLine(raw?.nodes ?? nodes);
  const chatNode = nodes.find((n) => n.kind === 'chat');
  const heading = target === 'all' ? 'All active chats' : chatNode?.title || title || 'This chat';
  const detail = selected ? byId.get(selected) ?? null : null;
  const focusNode = focused ? byId.get(focused) : null;

  const body = (() => {
    if (!graph) {
      if (loading) return <EmptyState size="fill" icon={<span className="spinner" aria-hidden="true" />} title="Reading the history" />;
      return <div style={{ margin: 'auto', padding: 'var(--s5)' }}><LoadError what="the agent graph" reason={error} recovery="Noyce tries again every few seconds. If it keeps failing, restart Noyce on this computer." onRetry={() => void reload()} retryLabel="Try again" /></div>;
    }
    if (!nodes.length) {
      return <EmptyState size="fill" icon={<Icon name="graph" size={28} />} title={target === 'all' ? 'No chats are active' : 'No steps yet'}
        reason={target === 'all' ? 'A chat shows here while an agent works or waits for you, and for 2 hours after it was last used.' : 'The graph fills in as soon as the agent writes its first step.'} />;
    }
    if (narrow) {
      const rows = treeRows(nodes, collapsed);
      return <ul className="ag-tree" role="tree" aria-label={`Agent graph: ${heading}`} style={{ '--trunk': treeTrunk(nodes) } as CSSProperties}>
        {rows.map(({ node, depth, hasChildren, gap }) => (
          <li key={node.id} role="treeitem" aria-level={depth + 1} aria-expanded={hasChildren ? !collapsed.has(node.id) : undefined} aria-selected={selected === node.id}
            className="ag-tree-item" data-status={node.status} data-kind={node.kind} data-gap={gap} style={{ '--depth': Math.min(depth, 8) } as CSSProperties}>
            {node.foldBranch ? <button type="button" className="icon-btn ag-tree-toggle" aria-label="Group branch" onClick={() => branch(node.foldBranch!)}><Icon name="minus" size={14} /></button> : hasChildren
              ? <button type="button" className="icon-btn ag-tree-toggle" aria-label={collapsed.has(node.id) ? `Show what is under ${node.title}` : `Hide what is under ${node.title}`} onClick={() => toggle(node.id)}>
                <Icon name={collapsed.has(node.id) ? 'chevronRight' : 'chevronDown'} size={14} /></button>
              : <span className="ag-tree-toggle" aria-hidden="true" />}
            <button type="button" className="ag-tree-row" onClick={() => choose(node)}>
              <Icon name={KIND_ICON[node.kind]} size={15} />
              <span className="ag-tree-text">
                <b className="ellipsis">{node.kind === 'more' && graph ? moreLabel(node, graph.expand_step) : node.title}</b>
                {node.kind !== 'more' && (node.stats ? formatStatsLine(node.stats) : node.subtitle) && (
                  <span className="ellipsis">{node.stats ? (formatStatsLine(node.stats) || node.subtitle) : node.subtitle}</span>
                )}
              </span>
              {filters.history && !!node.changes?.length && <span className="ag-history"><Icon name="clock" size={12} />{node.changes.length}</span>}
              <StatusMark status={node.status} errorCount={node.stats?.error_count} />
            </button>
          </li>
        ))}
      </ul>;
    }
    return <div className="ag-canvas" ref={canvas} tabIndex={0} role="group" aria-roledescription="graph"
      aria-label={`Agent graph: ${heading}. Arrow keys move between cards, Enter shows details, plus and minus zoom, 0 fits.`}
      aria-activedescendant={focused && layout.rects.has(focused) ? domId(paneId, focused) : undefined}
      onKeyDown={onKeyDown} onPointerDown={onPointerDown} onPointerMove={onPointerMove} onPointerUp={onPointerUp} onPointerCancel={onPointerUp}
      onFocus={() => { if (!focused && layout.order[0]) setFocused(layout.order[0]); }}>
      <div className="ag-world" data-far={far} style={{ transform: `translate(${transform.x}px, ${transform.y}px) scale(${transform.scale})`, width: layout.width, height: layout.height }}>
        <svg className="ag-edges" width={layout.width} height={layout.height} aria-hidden="true">
          {edges.map((edge) => {
            const a = layout.rects.get(edge.from)!, b = layout.rects.get(edge.to)!;
            const { d } = edgePath(a, b);
            return <path key={`${edge.from}>${edge.to}`} d={d} className={`ag-edge ${edge.kind}`} />;
          })}
        </svg>
        {edges.filter((edge) => edge.kind === 'handoff').map((edge) => {
          const target = layout.rects.get(edge.to)!;
          const label = handoffLabel(edge, graphClock);
          return <span key={`label-${edge.to}`} className="ag-edge-label" title={label} style={{ left: target.x + target.w / 2, top: target.y - 4 }}>{label}</span>;
        })}
        {shown.map((id) => {
          const node = byId.get(id)!;
          const r = layout.rects.get(id)!;
          const kids = layout.children.get(id)?.length ?? 0;
          const isFolded = collapsed.has(id);
          if (node.kind === 'more') {
            return <div key={id} id={domId(paneId, id)} role="button" tabIndex={-1} className="ag-node ag-more" data-focused={focused === id}
              style={{ left: r.x, top: r.y + CARD_H / 2 - 18, width: r.w }} onClick={() => choose(node)}>
              <Icon name="more" size={15} /> {graph ? moreLabel(node, graph.expand_step) : node.title}
            </div>;
          }
          const subline = node.stats ? (formatStatsLine(node.stats) || node.subtitle || KIND_LABEL[node.kind]) : (node.subtitle || KIND_LABEL[node.kind]);
          const hasErrors = node.status !== 'working' && (node.status !== 'done' || (node.stats?.error_count ?? 0) > 0);
          return <div key={id} id={domId(paneId, id)} role="button" tabIndex={-1} className="ag-node" data-kind={node.kind} data-status={node.status}
            data-focused={focused === id} data-selected={selected === id} aria-label={`${KIND_LABEL[node.kind]}: ${node.title}. ${STATUS_LABEL[node.status]}.`}
            style={{ left: r.x, top: r.y, width: r.w, height: r.h }} onClick={() => choose(node)}>
            <span className="ag-node-icon"><Icon name={KIND_ICON[node.kind]} size={15} /></span>
            <span className="ag-node-text">
              <span className="ag-node-line"><b className="ellipsis">{node.title}</b>{filters.history && !!node.changes?.length && <span className="ag-history" title="View change history"><Icon name="clock" size={12} />{node.changes.length}</span>}{node.status === 'working' && <StatusMark status="working" />}</span>
              {!far && <span className="ag-node-line"><span className="ellipsis">{subline}</span>{hasErrors && <StatusMark status={node.status} errorCount={node.stats?.error_count} />}</span>}
            </span>
            {far && hasErrors && <StatusMark status={node.status} errorCount={node.stats?.error_count} />}
            {node.foldBranch ? <button type="button" className="ag-collapse" aria-label="Group branch" onClick={event => { event.stopPropagation(); branch(node.foldBranch!); }}><Icon name="minus" size={12} /></button> : node.expand && node.expand.hidden > 0
              ? <button type="button" tabIndex={-1} className="ag-collapse" aria-label={`Show ${node.expand.hidden} in ${node.title}`}
                title={`Show ${node.expand.hidden} hidden`} onClick={(event) => { event.stopPropagation(); if (graph) setExpand((e) => expandAfter(e, node, graph.expand_step)); }}>
                +{node.expand.hidden}
              </button>
              : kids > 0 && <button type="button" tabIndex={-1} className="ag-collapse" aria-label={isFolded ? `Show ${kids} under ${node.title}` : `Hide what is under ${node.title}`}
                title={isFolded ? `Show ${kids} hidden` : 'Hide what is under this'} onClick={(event) => { event.stopPropagation(); toggle(id); }}>
                {isFolded ? `+${kids}` : <Icon name="minus" size={12} />}
              </button>}
          </div>;
        })}
      </div>
      <span className="sr-only" aria-live="polite">{focusNode ? `${KIND_LABEL[focusNode.kind]}: ${focusNode.title}. ${STATUS_LABEL[focusNode.status]}.` : ''}</span>
    </div>;
  })();

  return (
    <section className="panel ag-pane" data-pane={paneId} style={position} aria-label="Agent graph" ref={shell} data-narrow={narrow}>
      <header className="diff-head ag-head">
        {layoutControl}
        <span className="grow ag-title">
          <b>Agent graph</b>
          <span className="ellipsis">{heading}</span>
        </span>
        {summary && <span className="ag-summary">{summary}</span>}
        {!narrow && graph && nodes.length > 0 && <span className="ag-zoom" role="group" aria-label="Zoom">
          <button type="button" className="icon-btn" aria-label="Zoom out" title="Zoom out (-)" onClick={() => zoomBy(1 / 1.2)}><Icon name="minus" size={15} /></button>
          <button type="button" className="btn sm ghost ag-zoom-level" title="Show at 100%" onClick={actualSize}>{Math.round(transform.scale * 100)}%</button>
          <button type="button" className="icon-btn" aria-label="Zoom in" title="Zoom in (+)" onClick={() => zoomBy(1.2)}><Icon name="plus" size={15} /></button>
          <button type="button" className="btn sm" title="Fit the whole graph (0)" onClick={fit}>Fit</button>
        </span>}
        <button type="button" className="icon-btn" aria-label="Close Agent graph" title="Close. Nothing stops." onClick={onClose}><Icon name="close" size={16} /></button>
      </header>
      {raw && raw.nodes.length > 0 && <div className="ag-filters" role="group" aria-label="Graph visibility">
        {(['worker', 'subagent'] as const).map(key => <span key={key}>
          {key === 'worker' ? 'Workers' : 'Subagents'}
          <Select aria-label={key === 'worker' ? 'Workers' : 'Subagents'} value={filters[key]} onValueChange={value => filter({ ...filters, [key]: value as BranchMode })}>
            {['Grouped', 'Expanded', 'Hidden'].map(mode => <SelectOption key={mode} value={mode}>{mode}</SelectOption>)}
          </Select>
        </span>)}
        <button type="button" className="btn sm" aria-pressed={filters.history} onClick={() => filter({ ...filters, history: !filters.history })}>Changes</button>
      </div>}
      {error && graph && <p className="ag-note" role="status">Could not refresh: {error} Showing what was read {graph.generated_at ? ago(graph.generated_at) === 'now' ? 'just now' : `${ago(graph.generated_at)} ago` : 'last'}.</p>}
      {graph?.truncated && <p className="ag-note" role="status">This graph stopped at {graph.nodes.length.toLocaleString()} cards to stay quick. Open one chat's own graph to see the rest.</p>}
      {graph && graph.more_chats > 0 && <p className="ag-note" role="status">{graph.more_chats} more active {graph.more_chats === 1 ? 'chat is' : 'chats are'} not shown. Open a chat's own graph to see it.</p>}
      <div className="ag-body">
        {body}
        {detail && <Detail graphClock={graphClock} source={source} node={detail} graph={graph} busy={busy} narrow={narrow} onClose={() => { setSelected(null); canvas.current?.focus(); }}
          onDecide={decide} onLink={(link) => {
            if (link.kind === 'open_chat') onOpenChat(link.target);
            else if (link.kind === 'open_graph') onOpenGraph(link.target);
            else if (link.kind === 'open_diff') onOpenDiff(link.target);
          }} />}
      </div>
    </section>
  );
}

const STEP_ICON: Record<'tool' | 'skill' | 'mcp', string> = { tool: 'terminal', skill: 'star', mcp: 'apps' };

function SessionTurnList({ graphClock, detail, onOpenDiff, chatId }: { graphClock: typeof clock; detail: SessionDetail; onOpenDiff: (chatId: string) => void; chatId?: string }) {
  const [openTurns, setOpenTurns] = useState<Set<string>>(() => {
    const initial = new Set<string>();
    const last = detail.turns.at(-1);
    if (last) initial.add(last.id);
    for (const t of detail.turns) if (t.status === 'error') initial.add(t.id);
    return initial;
  });
  const [openSteps, setOpenSteps] = useState<Set<string>>(() => new Set());
  const toggleTurn = (id: string) => setOpenTurns((prev) => {
    const next = new Set(prev);
    if (next.has(id)) next.delete(id); else next.add(id);
    return next;
  });
  const toggleStep = (id: string) => setOpenSteps((prev) => {
    const next = new Set(prev);
    if (next.has(id)) next.delete(id); else next.add(id);
    return next;
  });
  if (!detail.turns.length) return null;
  return (
    <section className="ag-block ag-turns" aria-label="Turns and steps">
      <h4>Turns ({detail.turns.length}{detail.hidden_turns > 0 ? `, ${detail.hidden_turns} earlier omitted` : ''})</h4>
      <div className="ag-turn-list">
        {detail.turns.map((turn: SessionTurn) => {
          const isOpen = openTurns.has(turn.id);
          return (
            <div key={turn.id} className="ag-turn-item" data-status={turn.status}>
              <button type="button" className="ag-turn-toggle" aria-expanded={isOpen} onClick={() => toggleTurn(turn.id)}>
                <Icon name={isOpen ? 'chevronDown' : 'chevronRight'} size={14} />
                <span className="ag-turn-meta">
                  <b>{turn.title}</b>
                  {turn.started_at && <span className="ag-turn-time">{graphClock(turn.started_at)}</span>}
                </span>
                <span className="ag-turn-preview ellipsis">{turn.prompt || 'Carried on without a new message'}</span>
                <StatusMark status={turn.status} />
              </button>
              {isOpen && (
                <div className="ag-turn-body">
                  {turn.prompt && <div className="ag-turn-section">
                    <span className="ag-turn-label">Asked</span>
                    <pre className="prose">{turn.prompt}</pre>
                  </div>}
                  {turn.steps.length > 0 && <ul className="ag-step-list">
                    {turn.steps.map((step) => {
                      const stepOpen = openSteps.has(step.id);
                      const hasDetail = Boolean(step.input || step.output);
                      return (
                        <li key={step.id} className="ag-step-item" data-status={step.status}>
                          <button type="button" className="ag-step-row" aria-expanded={hasDetail ? stepOpen : undefined}
                            onClick={() => { if (hasDetail) toggleStep(step.id); }}>
                            <Icon name={STEP_ICON[step.kind]} size={13} />
                            <span className="ag-step-title">{step.title}</span>
                            {step.subtitle && <span className="ag-step-sub ellipsis">{step.subtitle}</span>}
                            <StatusMark status={step.status} />
                          </button>
                          {stepOpen && (
                            <div className="ag-step-detail">
                              {step.input && <pre>{step.input}</pre>}
                              {step.output && <pre className="ag-step-err">{step.output}</pre>}
                              {step.edits_files && chatId && (
                                <button type="button" className="btn sm" onClick={() => onOpenDiff(chatId)}>Open diff</button>
                              )}
                            </div>
                          )}
                        </li>
                      );
                    })}
                  </ul>}
                  {turn.error && <div className="ag-turn-section">
                    <span className="ag-turn-label">Error</span>
                    <pre>{turn.error}</pre>
                  </div>}
                  {turn.reply && <div className="ag-turn-section">
                    <span className="ag-turn-label">Reply</span>
                    <pre className="prose">{turn.reply}</pre>
                  </div>}
                </div>
              )}
            </div>
          );
        })}
      </div>
    </section>
  );
}

function Detail({ graphClock, source, node, graph, busy, narrow, onClose, onDecide, onLink }: {
  source: Source;
  node: GraphNode;
  graph: AgentGraph | null;
  busy: string;
  graphClock: typeof clock;
  narrow: boolean;
  onClose: () => void;
  onDecide: (node: GraphNode, allow: boolean) => void;
  onLink: (link: GraphLink) => void;
}) {
  const ref = useRef<HTMLElement>(null);
  useEffect(() => { ref.current?.focus(); }, [node.id]);
  const isSession = node.kind === 'session' || node.kind === 'subagent';
  const sessionKey = isSession ? (node.session_id ?? node.chat_id ?? '') : '';
  const [sessionDetail, setSessionDetail] = useState<SessionDetail | null>(null);
  const [sessionLoading, setSessionLoading] = useState(false);
  const [sessionError, setSessionError] = useState('');

  const loadSession = useCallback(async () => {
    if (!sessionKey) { setSessionDetail(null); setSessionError(''); return; }
    setSessionLoading(true);
    setSessionError('');
    try {
      const reply = await source.command({ type: 'agent_graph_session', session_id: sessionKey }, 'agent_graph_session', 15000);
      setSessionDetail(parseSessionDetail(reply));
    } catch (e) {
      setSessionError(reason(e));
    } finally {
      setSessionLoading(false);
    }
  }, [source, sessionKey]);

  useEffect(() => {
    setSessionDetail(null);
    if (sessionKey) void loadSession();
  }, [loadSession, sessionKey, node.updated_at]);

  const links = (node.links ?? []).filter((link) => link.kind !== 'approve');
  const permission = node.kind === 'permission' && node.approval_id;
  const handoffIn = graph?.edges.find((edge) => edge.kind === 'handoff' && edge.to === node.id);
  const stats = node.stats;
  const use = node.computer_use;
  return (
    <aside className={`ag-detail${narrow ? ' sheet' : ''}`} ref={ref} tabIndex={-1} aria-label={`Details: ${node.title}`}
      onKeyDown={(event) => { if (event.key === 'Escape') { event.stopPropagation(); onClose(); } }}>
      <header className="ag-detail-head">
        <span className="ag-node-icon"><Icon name={KIND_ICON[node.kind]} size={16} /></span>
        <span className="grow">
          <span className="ag-kind">{KIND_LABEL[node.kind]}</span>
          <b className="ag-detail-title">{node.title}</b>
        </span>
        <button type="button" className="icon-btn" aria-label="Close details" onClick={onClose}><Icon name="close" size={16} /></button>
      </header>
      <div className="ag-detail-body">
        {!!node.changes?.length && <section aria-label="Change history">
          <b>Change history</b>
          {node.changes.map(([at, label], i) => <p key={i} className="set-desc"><time dateTime={at}>{fullTime(at)}</time> · {label}</p>)}
        </section>}
        <p className="ag-status-line" data-status={node.status}>
          <StatusMark status={node.status} errorCount={stats?.error_count} />
          {node.status === 'done' && !stats?.error_count && <span>{use?.stopped ? 'Stopped by you' : 'Done'}</span>}
          {node.status === 'needs_you' && <span>{permission ? 'The agent is waiting for your answer.' : 'Waiting for you.'}</span>}
        </p>
        {(node.agent || node.model) && node.kind !== 'session' && <p className="set-desc">{[node.agent ? agentName(node.agent.split(':')[0]) : '', node.model].filter(Boolean).join(' · ')}</p>}
        {handoffIn && <p className="set-desc">{handoffLabel(handoffIn, graphClock)}.</p>}
        <dl className="ag-times">
          {node.started_at && <><dt>Started</dt><dd>{fullTime(node.started_at)}</dd></>}
          {node.updated_at && node.updated_at !== node.started_at && <><dt>{node.kind === 'permission' ? 'Expires' : use ? 'Last call' : 'Last update'}</dt><dd>{fullTime(node.updated_at)}</dd></>}
          {stats && stats.duration_ms != null && <><dt>Duration</dt><dd>{formatDuration(stats.duration_ms)}</dd></>}
          {stats && stats.cost_usd != null && stats.cost_trust !== 'unknown' && (
            <><dt>Cost</dt><dd>{money(stats.cost_usd, stats.cost_trust)}</dd></>
          )}
          {use && use.calls > 1 && <><dt>Duration</dt><dd>{formatDuration(use.duration_ms)}</dd></>}
          {use && <><dt>Activity</dt><dd>{computerUseText(use)}</dd></>}
          {stats && <><dt>Activity</dt><dd>{[
            `${stats.turns} ${stats.turns === 1 ? 'turn' : 'turns'}`,
            stats.tools ? `${stats.tools} ${stats.tools === 1 ? 'tool' : 'tools'}` : '',
            stats.skills ? `${stats.skills} ${stats.skills === 1 ? 'skill' : 'skills'}` : '',
            stats.mcp ? `${stats.mcp} MCP` : '',
            stats.files_changed ? `${filesText(stats)} changed` : '',
          ].filter(Boolean).join(' · ')}</dd></>}
        </dl>
        {!isSession && node.input && <section className="ag-block">
          <h4>{inputLabel(node.kind)}</h4>
          <pre className={permission ? undefined : 'prose'}>{node.input}</pre>
        </section>}
        {!isSession && node.output && <section className="ag-block">
          <h4>{node.status === 'error' ? 'What went wrong' : 'What it did last'}</h4>
          <pre className={permission ? undefined : 'prose'}>{node.output}</pre>
        </section>}
        {(node.note || sessionDetail?.note) && <p className="ag-note-inline">{sessionDetail?.note || node.note}</p>}
        {use && use.list.length > 0 && <section className="ag-block" aria-label="Calls">
          <h4>Calls ({use.calls}{use.hidden_calls > 0 ? `, ${use.hidden_calls} earlier omitted` : ''})</h4>
          <ul className="ag-step-list">
            {use.list.map((call, index) => <li key={index} className="ag-step-item ag-call" data-status={call.outcome === 'failed' ? 'error' : 'done'}>
              <span className="ag-turn-time">{graphClock(call.at)}</span>
              <span className="ag-step-title">{call.title}</span>
              {call.outcome && <span className="ag-call-outcome">{CALL_OUTCOME[call.outcome]}</span>}
              {call.detail && <span className="ag-step-sub">{call.detail}</span>}
            </li>)}
          </ul>
        </section>}
        {isSession && sessionLoading && !sessionDetail && <p className="ag-note-inline" role="status"><span className="spinner" aria-hidden="true" /> Loading turns and steps…</p>}
        {isSession && sessionError && (
          <div className="ag-note-inline" role="alert">
            Could not load turns: {sessionError}{' '}
            <button type="button" className="btn sm" onClick={() => void loadSession()}>Retry</button>
          </div>
        )}
        {isSession && sessionDetail && (
          <SessionTurnList graphClock={graphClock} detail={sessionDetail} chatId={node.chat_id} onOpenDiff={(id) => onLink({ kind: 'open_diff', label: 'Open diff', target: id })} />
        )}
      </div>
      {(permission || links.length > 0) && <footer className="ag-detail-actions">
        {permission && <>
          <button type="button" className="btn primary" disabled={!!busy} onClick={() => onDecide(node, true)}>{busy === 'approve' ? 'Approving…' : 'Approve'}</button>
          <button type="button" className="btn" disabled={!!busy} onClick={() => onDecide(node, false)}>{busy === 'deny' ? 'Denying…' : 'Deny'}</button>
        </>}
        {links.map((link, index) => link.kind === 'open_url'
          ? <a key={`${link.kind}${link.target}`} className="btn" href={link.target} target="_blank" rel="noreferrer noopener">{link.label}<Icon name="external" size={13} /></a>
          : <button key={`${link.kind}${link.target}`} type="button" className={`btn${!permission && index === 0 ? ' primary' : ''}`} onClick={() => onLink(link)}>{link.label}</button>)}
      </footer>}
    </aside>
  );
}

/** The Overview row that opens this chat's agent graph in a pane. */
export function AgentGraphRow({ onOpen }: { onOpen: () => void }) {
  return (
    <button type="button" className="ov-row" title="Big-picture view of sessions, subagents, approvals and results" aria-label="Agent graph. Opens in a pane." onClick={onOpen}>
      <Icon name="graph" /><span className="grow">Agent graph</span>
      <Icon name="forward" size={14} />
    </button>
  );
}
