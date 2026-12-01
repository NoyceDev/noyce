import { useEffect, useId, useRef, useState, type CSSProperties, type DragEvent, type PointerEvent } from 'react';
import { Icon } from './Icon';
import { defaultLayout, dockOverview, readLayout, readNamedLayouts, readToolDock, readToolOrder, movePane, visibleSplitTree, resizePaneSplit, firstPane, type SplitTree, type WorkspacePane, type DockEdge, type ToolLayout } from './workspace-layout';

const edges: DockEdge[] = ['left', 'right', 'top', 'bottom'];
const presets: { label: string; edge: DockEdge; ratio: number }[] = [
  { label: 'Chat first', edge: 'right', ratio: 0.3 },
  { label: 'Overview left', edge: 'left', ratio: 0.3 },
  { label: 'Stacked', edge: 'bottom', ratio: 0.35 },
];

function loadLayout(workspace: string, key: string) {
  const layout = readLayout(localStorage.getItem(key));
  if (layout.version !== 1) return layout;
  const dock = localStorage.getItem('gnomcode-tool-dock:' + workspace);
  const split = localStorage.getItem('gnomcode-tool-split:' + workspace);
  const order = localStorage.getItem('gnomcode-tool-order:' + workspace);
  if (dock === null && split === null && order === null) return layout;
  let parsed: unknown;
  try { parsed = JSON.parse(order ?? 'null'); } catch { /* use default ordering */ }
  return { ...layout, version: 2 as const, tools: { dock: readToolDock(dock), split: split === 'true', order: readToolOrder(parsed) } };
}

export function useWorkspaceLayout(workspace: string) {
  const key = 'gnomcode-workspace-layout:' + workspace;
  const presetsKey = 'gnomcode-workspace-presets:' + workspace;
  const [named, setNamed] = useState<ReturnType<typeof readNamedLayouts>>([]);
  const [saved, setSaved] = useState(() => {
    try { return loadLayout(workspace, key); } catch { return defaultLayout; }
  });
  const [maximized, setMaximized] = useState(false);
  const [dragging, setDragging] = useState(false);
  const [saveError, setSaveError] = useState(false);
  useEffect(() => {
    try { setSaved(loadLayout(workspace, key)); } catch { setSaved(defaultLayout); }
    try { setNamed(readNamedLayouts(localStorage.getItem(presetsKey))); } catch { setNamed([]); }
    setMaximized(false);
    setSaveError(false);
  }, [workspace, key, presetsKey]);

  const { axis, first, ratio } = saved.tree;
  const edge = edges[(axis === 'column' ? 2 : 0) + (first === 'overview' ? 0 : 1)];
  const apply = (layout: typeof saved) => {
    setSaved(layout);
    try { localStorage.setItem(key, JSON.stringify(layout)); setSaveError(false); }
    catch { setSaveError(true); }
  };
  const tools: ToolLayout = saved.tools ?? { dock: 'right', split: false, order: readToolOrder(null) };
  const setDock = (next: DockEdge, nextRatio = ratio) => apply({ ...saved, version: saved.tools ? 2 : 1, splitTree: undefined, tree: dockOverview(next, nextRatio).tree });
  const setTools = (update: Partial<ToolLayout>) => apply({ ...saved, version: 2, splitTree: undefined, tools: { ...tools, ...update } });
  const reset = () => apply({ ...defaultLayout, version: 2 });
  const savePreset = (name: string) => {
    const next = [...named, { name, layout: saved }];
    try { localStorage.setItem(presetsKey, JSON.stringify(next)); }
    catch { setSaveError(true); return false; }
    setNamed(next);
    setSaveError(false);
    return true;
  };
  return { move: (pane: WorkspacePane, target: WorkspacePane, placement: DockEdge | 'tab') => apply(movePane(saved, pane, target, placement)), edge, ratio, maximized, setMaximized, dragging, setDragging, setDock, saveError, named, saved, apply, savePreset, tools, setTools, reset };
}

type LayoutControls = ReturnType<typeof useWorkspaceLayout>;

export function OverviewLayout({ layout }: { layout: LayoutControls }) {
  const [open, setOpen] = useState(false);
  const [naming, setNaming] = useState(false);
  const [name, setName] = useState('');
  const inputId = useId();
  const duplicate = layout.named.some((preset) => preset.name === name.trim());
  const trigger = useRef<HTMLButtonElement>(null);
  const close = () => { setOpen(false); setNaming(false); setName(''); trigger.current?.focus(); };
  return <>
    <div className="overview-head">
      <div className="ov-label" draggable
        onDragStart={(e) => { e.dataTransfer.setData('text/plain', 'Overview'); setOpen(false); layout.setDragging(true); }}
        onDragEnd={() => layout.setDragging(false)}>Overview</div>
      <button type="button" ref={trigger} className="icon-btn overview-layout-toggle" aria-label="Overview layout"
        title="Overview layout" aria-expanded={open} onClick={() => setOpen(!open)}><Icon name="layout" /></button>
    </div>
    {open && <div className="overview-layout" onKeyDown={(e) => {
      if (e.key === 'Escape') { e.stopPropagation(); close(); }
    }}>
      <div role="group" aria-label="Dock Overview" className="overview-layout-edges">
        {edges.map((edge) => <button key={edge} type="button" className="overview-dock-choice" aria-pressed={layout.edge === edge}
          onClick={() => { layout.setDock(edge); close(); }}><span className="dock-diagram" data-edge={edge} aria-hidden="true" />{edge[0].toUpperCase() + edge.slice(1)}</button>)}
      </div>
      <label className="overview-preset">Preset
        <select value={(() => {
          const index = layout.named.findIndex((preset) => JSON.stringify(preset.layout) === JSON.stringify(layout.saved));
          return index >= 0 ? 'named-' + index : presets.find((preset) => preset.edge === layout.edge && preset.ratio === layout.ratio)?.edge ?? '';
        })()}
          onChange={(e) => {
            const value = e.target.value;
            if (value.startsWith('named-')) {
              const preset = layout.named[Number(value.slice(6))];
              if (preset) { layout.setMaximized(false); layout.apply(preset.layout); close(); }
              return;
            }
            const preset = presets.find((item) => item.edge === e.target.value);
            if (preset) { layout.setMaximized(false); layout.setDock(preset.edge, preset.ratio); close(); }
          }}>
          <option value="" disabled>Custom</option>
          {presets.map((preset) => <option key={preset.edge} value={preset.edge}>{preset.label}</option>)}
          {layout.named.map((preset, index) => <option key={preset.name} value={'named-' + index}>{preset.name}</option>)}
        </select>
      </label>
      {naming && <form onSubmit={(e) => {
        e.preventDefault();
        if (name.trim() && !duplicate && layout.savePreset(name.trim())) close();
      }}>
        <label htmlFor={inputId}>Preset name</label>
        <input id={inputId} autoFocus maxLength={60} value={name} onChange={(e) => setName(e.target.value)}
          aria-describedby={duplicate ? inputId + '-duplicate' : undefined} />
        {duplicate && <span id={inputId + '-duplicate'} role="status">That name is already in use.</span>}
        <button type="submit" className="btn" disabled={!name.trim() || duplicate}>Save preset</button>
      </form>}
      <div className="overview-layout-actions">
        {!naming && <button type="button" className="btn" onClick={() => setNaming(true)}>Save as preset</button>}
        <button type="button" className="btn" onClick={() => { layout.setMaximized(!layout.maximized); close(); }}>
          {layout.maximized ? 'Restore' : 'Maximize'}
        </button>
        <button type="button" className="btn" onClick={() => { layout.setMaximized(false); layout.reset(); close(); }}>Reset layout</button>
      </div>
    </div>}
    {layout.saveError && <span className="ov-label" role="status">Could not save layout. Try again.</span>}
  </>;
}

export function DockTargets({ layout }: { layout: LayoutControls }) {
  if (!layout.dragging) return null;
  return <div className="dock-targets" aria-hidden="true">
    {edges.map((edge) => <div key={edge} data-edge={edge} onDragOver={(e) => e.preventDefault()}
      onDrop={(e) => { e.preventDefault(); layout.setDock(edge); layout.setDragging(false); }}>{edge}</div>)}
  </div>;
}

export function OverviewDivider({ layout }: { layout: LayoutControls }) {
  const vertical = layout.edge === 'left' || layout.edge === 'right';
  const sign = layout.edge === 'left' || layout.edge === 'top' ? 1 : -1;
  const [resizing, setResizing] = useState(false);
  const offset = useRef(0);
  const start = (e: PointerEvent<HTMLButtonElement>) => {
    if (e.button !== 0) return;
    const bounds = e.currentTarget.getBoundingClientRect();
    offset.current = vertical ? e.clientX - bounds.left : e.clientY - bounds.top;
    if (sign < 0) offset.current -= vertical ? bounds.width : bounds.height;
    e.currentTarget.setPointerCapture(e.pointerId);
    setResizing(true);
  };
  return <button type="button" className={`resizer overview-divider${resizing ? ' dragging' : ''}`} role="separator"
    aria-orientation={vertical ? 'vertical' : 'horizontal'} aria-label="Resize overview panel"
    aria-valuemin={15} aria-valuemax={75} aria-valuenow={Math.round(layout.ratio * 100)}
    onPointerDown={start}
    onLostPointerCapture={() => setResizing(false)}
    onPointerMove={(e) => {
      if (!e.currentTarget.hasPointerCapture(e.pointerId)) return;
      const bounds = e.currentTarget.parentElement?.getBoundingClientRect();
      if (!bounds?.width || !bounds.height) return;
      const position = vertical ? (e.clientX - bounds.left - offset.current) / bounds.width : (e.clientY - bounds.top - offset.current) / bounds.height;
      layout.setDock(layout.edge, sign > 0 ? position : 1 - position);
    }}
    onKeyDown={(e) => {
      const previous = vertical ? 'ArrowLeft' : 'ArrowUp';
      const next = vertical ? 'ArrowRight' : 'ArrowDown';
      if (e.key !== previous && e.key !== next) return;
      e.preventDefault();
      layout.setDock(layout.edge, layout.ratio + (e.key === next ? 0.02 : -0.02) * sign);
    }} />;
}

export const paneLabels: Record<WorkspacePane, string> = {
  chat: 'Chat', overview: 'Overview', file: 'File', diff: 'Diff', terminal: 'Terminal',
};

export function MovePaneControl({ panes, move }: {
  panes: WorkspacePane[];
  move: LayoutControls['move'];
}) {
  const [pane, setPane] = useState<WorkspacePane>('chat');
  const [target, setTarget] = useState<WorkspacePane>('overview');
  const [placement, setPlacement] = useState<DockEdge | 'tab'>('right');
  const details = useRef<HTMLDetailsElement>(null);
  const trigger = useRef<HTMLElement>(null);
  const close = () => {
    if (details.current) details.current.open = false;
    trigger.current?.focus();
  };
  return <details className="move-workspace-pane workspace-tool-controls" ref={details} onKeyDown={(event) => {
    if (event.key === 'Escape' && details.current?.open) { event.stopPropagation(); close(); }
  }}>
    <summary className="icon-btn" ref={trigger} aria-label="Move workspace pane" title="Move workspace pane"><Icon name="layout" size={16} /></summary>
    <form className="workspace-tool-control-menu" onSubmit={(event) => {
      event.preventDefault();
      if (pane !== target && panes.includes(pane) && panes.includes(target)) { move(pane, target, placement); close(); }
    }}>
      <label className="workspace-tool-dock">Pane<select value={pane} onChange={(event) => setPane(event.target.value as WorkspacePane)}>
        {panes.map((item) => <option key={item} value={item}>{paneLabels[item]}</option>)}
      </select></label>
      <label className="workspace-tool-dock">Placement<select value={placement} onChange={(event) => setPlacement(event.target.value as DockEdge | 'tab')}>
        <option value="left">Left of</option><option value="right">Right of</option>
        <option value="top">Above</option><option value="bottom">Below</option><option value="tab">Tab with</option>
      </select></label>
      <label className="workspace-tool-dock">Target<select value={target} onChange={(event) => setTarget(event.target.value as WorkspacePane)}>
        {panes.map((item) => <option key={item} value={item}>{paneLabels[item]}</option>)}
      </select></label>
      <button type="submit" className="btn" disabled={pane === target || !panes.includes(pane) || !panes.includes(target)}>Move pane</button>
    </form>
  </details>;
}

export function useSplitPanes(layout: LayoutControls, panes: WorkspacePane[], preferred: WorkspacePane) {
  const [selected, setSelected] = useState<WorkspacePane[]>([]);
  const dividers: { first: WorkspacePane; second: WorkspacePane; vertical: boolean; span: number; ratio: number; position: CSSProperties }[] = [];
  const positions: Partial<Record<WorkspacePane, CSSProperties>> = {};
  const groups: { tabs: WorkspacePane[]; active: WorkspacePane; position: CSSProperties }[] = [];
  const tree = layout.saved.splitTree;
  const visible = tree && visibleSplitTree(tree, new Set(panes));
  const visit = (node: SplitTree, x: number, y: number, w: number, h: number) => {
    if ('tabs' in node) {
      const active = selected.find((pane) => node.tabs.includes(pane)) ?? node.tabs.find((pane) => pane === preferred) ?? node.tabs[0];
      const position = { left: x + '%', top: y + '%', width: w + '%', height: h + '%' };
      for (const pane of node.tabs) {
        positions[pane] = {
          '--pane-left': position.left,
          '--pane-top': node.tabs.length > 1 ? 'calc(' + y + '% + 36px)' : position.top,
          '--pane-width': position.width,
          '--pane-height': node.tabs.length > 1 ? 'max(0px, calc(' + h + '% - 36px))' : position.height,
          '--pane-visibility': pane === active ? 'visible' : 'hidden',
        } as CSSProperties;
      }
      if (node.tabs.length > 1) groups.push({ tabs: node.tabs, active, position });
      return;
    }
    const vertical = node.axis === 'row';
    dividers.push({
      first: firstPane(node.first), second: firstPane(node.second), ratio: node.ratio,
      vertical, span: vertical ? w : h,
      position: vertical
        ? { left: (x + w * node.ratio) + '%', top: y + '%', height: h + '%' }
        : { left: x + '%', top: (y + h * node.ratio) + '%', width: w + '%' },
    });
    if (vertical) {
      const width = w * node.ratio;
      visit(node.first, x, y, width, h);
      visit(node.second, x + width, y, w - width, h);
    } else {
      const height = h * node.ratio;
      visit(node.first, x, y, w, height);
      visit(node.second, x, y + height, w, h - height);
    }
  };
  if (visible) visit(visible, 0, 0, 100, 100);
  return { positions, groups, dividers, select: (pane: WorkspacePane) => setSelected((list) => [pane, ...list.filter((item) => item !== pane)]) };
}

const paneDragType = 'application/x-gnomcode-workspace-pane';

export function startPaneDrag(event: DragEvent, pane: WorkspacePane) {
  event.dataTransfer.setData(paneDragType, pane);
  event.dataTransfer.effectAllowed = 'move';
}

export function PaneDragHandle({ pane }: { pane: WorkspacePane }) {
  const label = 'Drag ' + paneLabels[pane];
  return <span className="pane-drag-handle" title={label} aria-hidden="true" draggable
    onDragStart={(event) => startPaneDrag(event, pane)}><Icon name="layout" size={14} /></span>;
}

export function usePaneDrop(panes: WorkspacePane[], move: LayoutControls['move']) {
  const [hint, setHint] = useState<{ pane: WorkspacePane; placement: DockEdge | 'tab' }>();
  const target = (event: DragEvent) => {
    if (!event.dataTransfer.types.includes(paneDragType) || !(event.target instanceof Element)) return;
    const group = event.target.closest<HTMLElement>('[data-tab-pane]');
    const tab = panes.find((item) => item === group?.dataset.tabPane);
    if (tab) return { pane: tab, placement: 'tab' as const };
    const element = event.target.closest<HTMLElement>('[data-pane]');
    const pane = panes.find((item) => item === element?.dataset.pane);
    if (!element || !pane) return;
    const bounds = element.getBoundingClientRect();
    const x = (event.clientX - bounds.left) / bounds.width;
    const y = (event.clientY - bounds.top) / bounds.height;
    const nearest = Math.min(x, y, 1 - x, 1 - y);
    const placement: DockEdge | 'tab' = nearest >= 0.25 ? 'tab'
      : nearest === x ? 'left' : nearest === y ? 'top' : nearest === 1 - x ? 'right' : 'bottom';
    return { pane, placement };
  };
  return { hint, events: {
    onDragOver: (event: DragEvent) => {
      const next = target(event);
      if (next) {
        event.preventDefault();
        event.dataTransfer.dropEffect = 'move';
      }
      setHint((current) => current?.pane === next?.pane && current?.placement === next?.placement ? current : next);
    },
    onDragLeave: (event: DragEvent) => {
      if (!(event.relatedTarget instanceof Node) || !event.currentTarget.contains(event.relatedTarget)) setHint(undefined);
    },
    onDragEnd: () => setHint(undefined),
    onDrop: (event: DragEvent) => {
      const next = target(event);
      const pane = panes.find((item) => item === event.dataTransfer.getData(paneDragType));
      if (next && pane) { event.preventDefault(); move(pane, next.pane, next.placement); }
      setHint(undefined);
    },
  } };
}

export function SplitDividers({ layout, dividers }: {
  layout: LayoutControls;
  dividers: ReturnType<typeof useSplitPanes>['dividers'];
}) {
  const pointer = useRef<{ start: number; ratio: number; span: number } | undefined>(undefined);
  return dividers.map(({ first, second, vertical, span, ratio, position }) => {
    const resize = (next: number) => {
      const node = layout.saved.splitTree;
      if (node) layout.apply({ ...layout.saved, splitTree: resizePaneSplit(node, first, second, next) });
    };
    return <button key={first + ':' + second} type="button" role="separator"
      aria-label={'Resize ' + paneLabels[first] + ' and ' + paneLabels[second]}
      aria-valuemin={15} aria-valuemax={85} aria-valuenow={Math.round(ratio * 100)}
      aria-orientation={vertical ? 'vertical' : 'horizontal'} className="resizer split-pane-divider" style={position}
      onPointerDown={(event) => {
        if (event.button !== 0) return;
        const bounds = event.currentTarget.parentElement?.getBoundingClientRect();
        const size = bounds && (vertical ? bounds.width : bounds.height) * span / 100;
        if (!size) return;
        pointer.current = { start: vertical ? event.clientX : event.clientY, ratio, span: size };
        event.currentTarget.setPointerCapture(event.pointerId);
      }}
      onPointerMove={(event) => {
        const start = pointer.current;
        if (start && event.currentTarget.hasPointerCapture(event.pointerId)) {
          resize(start.ratio + ((vertical ? event.clientX : event.clientY) - start.start) / start.span);
        }
      }}
      onLostPointerCapture={() => { pointer.current = undefined; }}
      onKeyDown={(event) => {
        const direction = event.key === (vertical ? 'ArrowRight' : 'ArrowDown') ? 1
          : event.key === (vertical ? 'ArrowLeft' : 'ArrowUp') ? -1 : 0;
        if (direction) { event.preventDefault(); resize(ratio + direction * 0.02); }
      }} />;
  });
}
