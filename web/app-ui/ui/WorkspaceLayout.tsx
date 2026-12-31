import { Select, SelectOption } from './Select';
import { useEffect, useId, useRef, useState, type CSSProperties, type DragEvent, type PointerEvent } from 'react';
import { Confirm } from './Confirm';
import { Icon } from './Icon';
import {
  computeGridLayout,
  ensurePanes,
  defaultLayout,
  dockToolPanes,
  redockOverview,
  readLayout,
  readNamedLayouts,
  readToolDock,
  readToolOrder,
  resizeGridColumn,
  resizeGridRow,
  overviewEdge,
  movePane,
  type ColDivider,
  type DockEdge,
  type Layout,
  type Placement,
  type RowDivider,
  type ToolLayout,
  type WorkspacePane,
} from './workspace-layout';

const edges: DockEdge[] = ['left', 'right', 'top', 'bottom'];
/** A chat pane's cell is never dragged narrower than this: below it the header and message box no longer fit one row. */
const CHAT_MIN_WIDTH = 320;
const isChatPane = (pane: WorkspacePane) => pane === 'chat' || pane.startsWith('chat:');

/** Layout command names, shared by the Overview layout menu and the command palette so both read the same. */
export const layoutText = {
  undo: 'Undo layout',
  reset: 'Reset layout',
  maximize: 'Maximize Overview',
  restore: 'Restore Overview',
  dock: (edge: DockEdge) => `Dock Overview ${edge}`,
};
const presets: { label: string; edge: DockEdge; ratio: number }[] = [
  { label: 'Chat first', edge: 'right', ratio: 0.3 },
  { label: 'Overview left', edge: 'left', ratio: 0.3 },
  { label: 'Stacked', edge: 'bottom', ratio: 0.35 },
];

function loadLayout(workspace: string, key: string): Layout {
  const layout = readLayout(localStorage.getItem(key));
  if (layout.version !== 1) return layout;
  const dock = localStorage.getItem('noyce-tool-dock:' + workspace);
  const split = localStorage.getItem('noyce-tool-split:' + workspace);
  const order = localStorage.getItem('noyce-tool-order:' + workspace);
  if (dock === null && split === null && order === null) return layout;
  let parsed: unknown;
  try { parsed = JSON.parse(order ?? 'null'); } catch { /* use default ordering */ }
  return readLayout(JSON.stringify({
    ...layout,
    version: 2,
    tools: { dock: readToolDock(dock), split: split === 'true', order: readToolOrder(parsed) },
  }));
}

export function useWorkspaceLayout(workspace: string) {
  const key = 'noyce-workspace-layout:' + workspace;
  const presetsKey = 'noyce-workspace-presets:' + workspace;
  const [named, setNamed] = useState<ReturnType<typeof readNamedLayouts>>([]);
  const [saved, setSaved] = useState<Layout>(() => {
    try { return loadLayout(workspace, key); } catch { return defaultLayout; }
  });
  const [undoStack, setUndoStack] = useState<Layout[]>([]);
  const [maximized, setMaximized] = useState(false);
  const [dragging, setDragging] = useState(false);
  const [saveError, setSaveError] = useState(false);

  useEffect(() => {
    try { setSaved(loadLayout(workspace, key)); } catch { setSaved(defaultLayout); }
    try { setNamed(readNamedLayouts(localStorage.getItem(presetsKey))); } catch { setNamed([]); }
    setUndoStack([]);
    setMaximized(false);
    setSaveError(false);
  }, [workspace, key, presetsKey]);

  const { axis, first, ratio } = saved.tree;
  const storedEdge = edges[(axis === 'column' ? 2 : 0) + (first === 'overview' ? 0 : 1)];
  // The grid is the truth: a drag moves Overview without rewriting the stored edge.
  const placed = overviewEdge(saved.grid);
  const edge = placed ?? storedEdge;
  const edgeKnown = placed !== null || !saved.grid.cells.some((c) => c.tabs.includes('overview'));

  const write = (layout: Layout) => {
    try { localStorage.setItem(key, JSON.stringify(layout)); setSaveError(false); }
    catch { setSaveError(true); }
  };

  // persist=false is for drags: the layout updates live and commit() writes it once on pointer up.
  const apply = (layout: Layout, recordUndo = true, persist = true) => {
    if (recordUndo) {
      setUndoStack((prev) => [...prev.slice(-9), saved]);
    }
    setSaved(layout);
    if (persist) write(layout);
  };
  const commit = () => write(saved);

  const undo = () => {
    setUndoStack((prev) => {
      if (!prev.length) return prev;
      const previous = prev[prev.length - 1];
      setSaved(previous);
      try { localStorage.setItem(key, JSON.stringify(previous)); setSaveError(false); }
      catch { setSaveError(true); }
      return prev.slice(0, -1);
    });
  };

  const tools: ToolLayout = saved.tools ?? { dock: 'right', split: false, order: readToolOrder(null) };
  // Moving Overview keeps every other pane where it is; only Overview changes place and size.
  const setDock = (next: DockEdge, nextRatio = ratio, persist = true) => apply(redockOverview(saved, next, nextRatio), true, persist);
  const setTools = (update: Partial<ToolLayout>) => apply({ ...saved, tools: { ...tools, ...update } });
  /** Docks the open tool panes beside the chat, as tabs or split, and remembers the choice. */
  const arrangeTools = (open: readonly WorkspacePane[], update: Partial<Pick<ToolLayout, 'dock' | 'split'>>) => {
    const next = { ...tools, ...update };
    apply({ ...dockToolPanes(saved, open, next.dock, next.split), tools: next });
  };
  const reset = () => apply(defaultLayout);

  const writePresets = (next: typeof named) => {
    try { localStorage.setItem(presetsKey, JSON.stringify(next)); }
    catch { setSaveError(true); return false; }
    setNamed(next);
    setSaveError(false);
    return true;
  };
  const savePreset = (name: string) => writePresets([...named, { name, layout: saved }]);
  const renamePreset = (from: string, to: string) => writePresets(named.map((preset) => (preset.name === from ? { ...preset, name: to } : preset)));
  const deletePreset = (name: string) => writePresets(named.filter((preset) => preset.name !== name));

  return {
    move: (pane: WorkspacePane, target: WorkspacePane, placement: Placement, open?: ReadonlySet<WorkspacePane>) => apply(movePane(saved, pane, target, placement, open)),
    edge,
    edgeKnown,
    ratio,
    maximized,
    setMaximized,
    dragging,
    setDragging,
    setDock,
    saveError,
    named,
    saved,
    apply,
    commit,
    undo,
    canUndo: undoStack.length > 0,
    savePreset,
    renamePreset,
    deletePreset,
    tools,
    setTools,
    arrangeTools,
    reset,
  };
}

type LayoutControls = ReturnType<typeof useWorkspaceLayout>;

export function OverviewLayout({ layout }: { layout: LayoutControls }) {
  const [open, setOpen] = useState(false);
  const [naming, setNaming] = useState(false);
  const [name, setName] = useState('');
  // The saved preset being renamed, and the one waiting for delete confirmation.
  const [renaming, setRenaming] = useState<string | null>(null);
  const [deleting, setDeleting] = useState<string | null>(null);
  const inputId = useId();
  const trimmed = name.trim();
  const duplicate = layout.named.some((preset) => preset.name === trimmed && preset.name !== renaming);
  const trigger = useRef<HTMLButtonElement>(null);
  const close = () => { setOpen(false); setNaming(false); setRenaming(null); setName(''); trigger.current?.focus(); };
  const stopNaming = () => { setNaming(false); setRenaming(null); setName(''); };
  return <>
    <div className="overview-head">
      <PaneDragHandle pane="overview" />
      <div className="ov-label grow" draggable
        onDragStart={(e) => { e.dataTransfer.setData('text/plain', 'Overview'); setOpen(false); layout.setDragging(true); }}
        onDragEnd={() => layout.setDragging(false)}>Overview</div>
      <button type="button" ref={trigger} className="icon-btn overview-layout-toggle" aria-label="Overview layout"
        title="Overview layout" aria-expanded={open} onClick={() => (open ? close() : setOpen(true))}><Icon name="layout" /></button>
    </div>
    {open && <div className="overview-layout" onKeyDown={(e) => {
      if (e.key !== 'Escape' || deleting) return;
      e.stopPropagation();
      if (naming || renaming) stopNaming(); else close();
    }}>
      <div role="group" aria-label="Dock Overview" className="overview-layout-edges">
        {edges.map((edge) => <button key={edge} type="button" className="overview-dock-choice" aria-pressed={layout.edgeKnown && layout.edge === edge} title={layoutText.dock(edge)}
          onClick={() => { layout.setDock(edge); close(); }}><span className="dock-diagram" data-edge={edge} aria-hidden="true" />{edge[0].toUpperCase() + edge.slice(1)}</button>)}
      </div>
      <label className="overview-preset">Preset
        <Select aria-label="Preset" value={(() => {
          const index = layout.named.findIndex((preset) => JSON.stringify(preset.layout) === JSON.stringify(layout.saved));
          return index >= 0 ? 'named-' + index : presets.find((preset) => preset.edge === layout.edge && preset.ratio === layout.ratio)?.edge ?? '';
        })()}
          onValueChange={(nextValue) => {
            const value = nextValue;
            if (value.startsWith('named-')) {
              const preset = layout.named[Number(value.slice(6))];
              if (preset) { layout.setMaximized(false); layout.apply(preset.layout); close(); }
              return;
            }
            const preset = presets.find((item) => item.edge === nextValue);
            if (preset) { layout.setMaximized(false); layout.setDock(preset.edge, preset.ratio); close(); }
          }}>
          <SelectOption value="" disabled>Custom</SelectOption>
          {presets.map((preset) => <SelectOption key={preset.edge} value={preset.edge}>{preset.label}</SelectOption>)}
          {layout.named.map((preset, index) => <SelectOption key={preset.name} value={'named-' + index}>{preset.name}</SelectOption>)}
        </Select>
      </label>
      {layout.named.length > 0 && <ul className="overview-presets" aria-label="Saved presets">
        {layout.named.map((preset) => <li key={preset.name}>
          <span className="grow ellipsis" title={preset.name}>{preset.name}</span>
          <button type="button" className="icon-btn" aria-label={`Rename preset ${preset.name}`} title="Rename" onClick={() => { setNaming(false); setRenaming(preset.name); setName(preset.name); }}><Icon name="pencil" size={15} /></button>
          <button type="button" className="icon-btn danger" aria-label={`Delete preset ${preset.name}`} title="Delete" onClick={() => setDeleting(preset.name)}><Icon name="trash" size={15} /></button>
        </li>)}
      </ul>}
      {(naming || renaming) && <form onSubmit={(e) => {
        e.preventDefault();
        if (!trimmed || duplicate) return;
        // A new preset closes the menu as before; a rename stays open so the list shows the new name.
        if (renaming) { if (trimmed === renaming || layout.renamePreset(renaming, trimmed)) stopNaming(); }
        else if (layout.savePreset(trimmed)) close();
      }}>
        <label htmlFor={inputId}>{renaming ? `New name for ${renaming}` : 'Preset name'}</label>
        <input id={inputId} autoFocus maxLength={60} value={name} onChange={(e) => setName(e.target.value)}
          aria-describedby={duplicate ? inputId + '-duplicate' : undefined} />
        {duplicate && <span id={inputId + '-duplicate'} role="status">That name is already in use. Choose another name.</span>}
        <div className="overview-layout-actions">
          <button type="submit" className="btn" disabled={!trimmed || duplicate}>{renaming ? 'Save name' : 'Save preset'}</button>
          <button type="button" className="btn" onClick={stopNaming}>Cancel</button>
        </div>
      </form>}
      <div className="overview-layout-actions">
        {!naming && !renaming && <button type="button" className="btn" onClick={() => setNaming(true)}>Save as preset</button>}
        <button type="button" className="btn" onClick={() => { layout.setMaximized(!layout.maximized); close(); }}>
          {layout.maximized ? layoutText.restore : layoutText.maximize}
        </button>
        {layout.canUndo && <button type="button" className="btn" onClick={() => { layout.undo(); close(); }}>{layoutText.undo}</button>}
        <button type="button" className="btn" onClick={() => { layout.setMaximized(false); layout.reset(); close(); }}>{layoutText.reset}</button>
      </div>
    </div>}
    {deleting && <Confirm title={`Delete preset ${deleting}?`}
      body="The preset is removed from this project. The layout on screen stays as it is."
      action="Delete preset" onCancel={() => setDeleting(null)}
      onConfirm={() => { const target = deleting; setDeleting(null); layout.deletePreset(target); }} />}
    {layout.saveError && <span className="ov-label" role="status">Could not save the layout because browser storage is full or blocked. Free some space or allow site storage, then try again.</span>}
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
    onLostPointerCapture={() => { setResizing(false); layout.commit(); }}
    onPointerMove={(e) => {
      if (!e.currentTarget.hasPointerCapture(e.pointerId)) return;
      const bounds = e.currentTarget.parentElement?.getBoundingClientRect();
      if (!bounds?.width || !bounds.height) return;
      const position = vertical ? (e.clientX - bounds.left - offset.current) / bounds.width : (e.clientY - bounds.top - offset.current) / bounds.height;
      layout.setDock(layout.edge, sign > 0 ? position : 1 - position, false);
    }}
    onKeyDown={(e) => {
      const previous = vertical ? 'ArrowLeft' : 'ArrowUp';
      const next = vertical ? 'ArrowRight' : 'ArrowDown';
      if (e.key !== previous && e.key !== next) return;
      e.preventDefault();
      layout.setDock(layout.edge, layout.ratio + (e.key === next ? 0.02 : -0.02) * sign);
    }} />;
}

/** Titles of open instance panes ("chat:<id>", "terminal:<id>"), set by the workspace as it renders them. */
export const paneTitles = new Map<string, string>();
export const chatPaneTitles = paneTitles;

export const paneLabels: Record<WorkspacePane, string> = new Proxy({
  chat: 'Chat', overview: 'Overview', file: 'File', diff: 'Diff', terminal: 'Terminal', git: 'Git', spotify: 'Spotify', device: 'Device',
} as Record<WorkspacePane, string>, { get: (labels, key: string) => labels[key as WorkspacePane] ?? paneTitles.get(key) ?? (key.startsWith('file:') ? key.slice(5).split(/[\\/]/).pop()
  : key.startsWith('chat:') ? 'Chat'
  : (key.startsWith('browser:') ? 'Browser ' : 'Terminal ') + key.slice(key.indexOf(':') + 1, key.indexOf(':') + 9)) });

export function MovePaneControl({ panes, move, canUndo, onUndo }: {
  panes: WorkspacePane[];
  move: LayoutControls['move'];
  canUndo?: boolean;
  onUndo?: () => void;
}) {
  const [pane, setPane] = useState<WorkspacePane>('chat');
  const [target, setTarget] = useState<WorkspacePane>('overview');
  const [placement, setPlacement] = useState<Placement>('right');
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
      <label className="workspace-tool-dock">Pane<Select aria-label="Pane" value={pane} onValueChange={(nextValue) => setPane(nextValue as WorkspacePane)}>
        {panes.map((item) => <SelectOption key={item} value={item}>{paneLabels[item]}</SelectOption>)}
      </Select></label>
      <label className="workspace-tool-dock">Placement<Select aria-label="Placement" value={placement} onValueChange={(nextValue) => setPlacement(nextValue as Placement)}>
        <SelectOption value="left">Left of</SelectOption><SelectOption value="right">Right of</SelectOption>
        <SelectOption value="top">Above</SelectOption><SelectOption value="bottom">Below</SelectOption>
        <SelectOption value="tab">Tab with</SelectOption><SelectOption value="swap">Swap with</SelectOption>
      </Select></label>
      <label className="workspace-tool-dock">Target<Select aria-label="Target" value={target} onValueChange={(nextValue) => setTarget(nextValue as WorkspacePane)}>
        {panes.map((item) => <SelectOption key={item} value={item}>{paneLabels[item]}</SelectOption>)}
      </Select></label>
      <div style={{ display: 'flex', gap: 'var(--s2)' }}>
        <button type="submit" className="btn" disabled={pane === target || !panes.includes(pane) || !panes.includes(target)}>Move pane</button>
        {canUndo && onUndo && <button type="button" className="btn" onClick={() => { onUndo(); close(); }}>{layoutText.undo}</button>}
      </div>
    </form>
  </details>;
}

export function useSplitPanes(layout: LayoutControls, panes: WorkspacePane[], preferred: WorkspacePane, maxCols = 9) {
  const [selected, setSelected] = useState<WorkspacePane[]>([]);
  const [resizeHighlight, setResizeHighlight] = useState<{ pane: WorkspacePane; edge: DockEdge }>();
  const registered = ensurePanes(layout.saved, panes);
  const paneKey = panes.join('\n');
  useEffect(() => {
    if (registered !== layout.saved) layout.apply(registered, false);
  }, [paneKey, layout.saved]); // eslint-disable-line react-hooks/exhaustive-deps
  const shown: ReadonlySet<WorkspacePane> = new Set(panes);
  const computed = computeGridLayout(registered.grid, shown, maxCols);
  const activePane = selected.find((pane) => panes.includes(pane)) ?? (panes.includes(preferred) ? preferred : 'chat');
  const positions: Partial<Record<WorkspacePane, CSSProperties>> = {};
  const groups: { tabs: WorkspacePane[]; active: WorkspacePane; position: CSSProperties }[] = [];

  for (const cell of computed.cells) {
    const active = selected.find((pane) => cell.tabs.includes(pane)) ?? cell.tabs.find((pane) => pane === preferred) ?? cell.tabs[0];
    const edgeStyle: CSSProperties = cell.x === 0 ? { borderLeftColor: 'var(--workspace-resize-color, var(--line))' } : {};
    if (resizeHighlight && cell.tabs.includes(resizeHighlight.pane)) {
      const property = { left: 'borderLeftColor', right: 'borderRightColor', top: 'borderTopColor', bottom: 'borderBottomColor' } as const;
      edgeStyle[property[resizeHighlight.edge]] = 'var(--accent)';
    }
    const position = { left: cell.x + '%', top: cell.y + '%', width: cell.w + '%', height: cell.h + '%', ...edgeStyle };
    for (const pane of cell.tabs) {
      positions[pane] = {
        ...edgeStyle,
        '--pane-mobile-display': pane === activePane ? 'flex' : 'none',
        '--pane-left': position.left,
        '--pane-top': cell.tabs.length > 1 ? 'calc(' + cell.y + '% + 40px)' : position.top,
        '--pane-width': position.width,
        '--pane-height': cell.tabs.length > 1 ? 'max(0px, calc(' + cell.h + '% - 44px))' : position.height,
        '--pane-visibility': pane === active ? 'visible' : 'hidden',
        ...(cell.tabs.length > 1 ? { borderTop: 0, borderRadius: '0 0 10px 10px', height: 'max(0px, calc(' + cell.h + '% - 44px))', top: 'calc(' + cell.y + '% + 40px)' } : {}),
      } as CSSProperties;
    }
    if (cell.tabs.length > 1) groups.push({ tabs: cell.tabs, active, position });
  }

  return {
    positions,
    activePane,
    cells: computed.cells.map((cell) => ({ tabs: cell.tabs, active: groups.find((group) => group.tabs === cell.tabs)?.active ?? cell.tabs[0] })),
    /** Where `pane` ends up after this move, in percent of the workspace. */
    preview: (pane: WorkspacePane, target: WorkspacePane, placement: Placement) =>
      computeGridLayout(movePane(registered, pane, target, placement, shown).grid, shown, maxCols).cells.find((cell) => cell.tabs.includes(pane)),
    highlightEdge: (pane?: WorkspacePane, edge?: DockEdge) => setResizeHighlight(pane && edge ? { pane, edge } : undefined),
    groups,
    colDividers: computed.colDividers.map((divider) => ({ ...divider,
      leftPane: groups.find((group) => group.tabs.includes(divider.leftPane))?.active ?? divider.leftPane,
      rightPane: groups.find((group) => group.tabs.includes(divider.rightPane))?.active ?? divider.rightPane,
      open: shown,
    })),
    rowDividers: computed.rowDividers.map((divider) => ({ ...divider,
      topPane: groups.find((group) => group.tabs.includes(divider.topPane))?.active ?? divider.topPane,
      bottomPane: groups.find((group) => group.tabs.includes(divider.bottomPane))?.active ?? divider.bottomPane,
    })),
    select: (pane: WorkspacePane) => setSelected((list) => [pane, ...list.filter((item) => item !== pane)]),
  };
}

const paneDragType = 'application/x-noyce-workspace-pane';

export function startPaneDrag(event: DragEvent, pane: WorkspacePane) {
  event.dataTransfer.setData(paneDragType, pane);
  event.dataTransfer.effectAllowed = 'move';
  // The browser would drag a picture of the small grip: show the pane's name instead.
  const chip = Object.assign(document.createElement('div'), { className: 'pane-drag-chip', textContent: paneLabels[pane] });
  document.querySelector('.app')?.append(chip);
  event.dataTransfer.setDragImage(chip, -12, -8);
  setTimeout(() => chip.remove());
}

export function PaneDragHandle({ pane }: { pane: WorkspacePane }) {
  const label = 'Drag ' + paneLabels[pane];
  return <span className="pane-drag-handle" title={label} aria-hidden="true" draggable
    onDragStart={(event) => startPaneDrag(event, pane)}><Icon name="grip" size={14} /></span>;
}

const placementText: Record<Exclude<Placement, 'swap'>, string> = {
  left: 'Dock left',
  right: 'Dock right',
  top: 'Dock above',
  bottom: 'Dock below',
  tab: 'Add as a tab',
};
/** The top of a pane (its header, or a group's tabs) always takes the pane as a tab. */
const TAB_STRIP = 44;

type DropHint = { target: WorkspacePane; placement: Exclude<Placement, 'swap'>; style: CSSProperties };

/**
 * Dragging a pane. While one is held, a layer covers every pane, so editors, terminals and browser pages
 * cannot swallow the drag, and shows the place the pane will take. Near an edge it splits, anywhere else it joins as a tab.
 */
export function usePaneDrop(panes: WorkspacePane[], split: Pick<ReturnType<typeof useSplitPanes>, 'cells' | 'preview'>, move: LayoutControls['move']) {
  const [held, setHeld] = useState<WorkspacePane>();
  const [hint, setHint] = useState<DropHint>();
  const end = () => { setHeld(undefined); setHint(undefined); };
  useEffect(() => {
    if (!held) return;
    // The dragged tab can leave the page before its dragend: the pointer only moves again once the drag is over.
    window.addEventListener('dragend', end); window.addEventListener('pointermove', end);
    return () => { window.removeEventListener('dragend', end); window.removeEventListener('pointermove', end); };
  }, [held]);

  const locate = (event: DragEvent): DropHint | undefined => {
    if (!held) return;
    const root = event.currentTarget.getBoundingClientRect();
    // The Overview can float over the others, so it is asked first.
    for (const { tabs, active } of [...split.cells].sort((a, b) => Number(b.tabs.includes('overview')) - Number(a.tabs.includes('overview')))) {
      const box = event.currentTarget.querySelector(`[data-pane="${CSS.escape(active)}"]`)?.getBoundingClientRect();
      if (!box) continue;
      const top = box.top - (tabs.length > 1 ? 40 : 0);
      const x = event.clientX - box.left, y = event.clientY - top, height = box.bottom - top;
      if (x < 0 || y < 0 || x > box.width || y > height) continue;
      const [nearest, edge, room] = ([[x, 'left', box.width], [box.width - x, 'right', box.width], [y - TAB_STRIP, 'top', height], [height - y, 'bottom', height]] as const)
        .reduce((a, b) => (b[0] < a[0] ? b : a));
      const placement = y < TAB_STRIP || nearest > Math.min(140, room / 4) ? 'tab' : edge;
      // On its own place it stays put; at the edge of its own group it splits off from a sibling.
      const target = tabs.includes(held) ? tabs.find((tab) => tab !== held) : active;
      if (!target || (placement === 'tab' && tabs.includes(held))) return;
      const at = placement === 'tab' ? undefined : split.preview(held, target, placement);
      return { target, placement, style: at ? { left: `${at.x}%`, top: `${at.y}%`, width: `${at.w}%`, height: `${at.h}%` }
        : { left: box.left - root.left, top: top - root.top, width: box.width, height } };
    }
  };

  return {
    layer: held && <div className="pane-drop-layer">
      {hint && <div className="pane-drop-preview" data-placement={hint.placement} style={hint.style}><span>{placementText[hint.placement]}</span></div>}
    </div>,
    events: {
      onDragStart: (event: DragEvent) => {
        const pane = panes.find((item) => item === event.dataTransfer.getData(paneDragType));
        // Chromium drops the drag when its source is covered while it starts.
        if (pane) setTimeout(() => setHeld(pane));
      },
      onDragOver: (event: DragEvent) => {
        const next = locate(event);
        if (next) { event.preventDefault(); event.dataTransfer.dropEffect = 'move'; }
        setHint((now) => (now?.target === next?.target && now?.placement === next?.placement ? now : next));
      },
      onDragLeave: (event: DragEvent) => {
        if (!(event.relatedTarget instanceof Node) || !event.currentTarget.contains(event.relatedTarget)) setHint(undefined);
      },
      onDrop: (event: DragEvent) => {
        const next = locate(event);
        if (held && next) { event.preventDefault(); move(held, next.target, next.placement, new Set(panes)); }
        end();
      },
    },
  };
}

export function SplitDividers({ layout, colDividers, rowDividers, highlightEdge, onClosePane }: {
  layout: LayoutControls;
  colDividers: (ColDivider & { open?: ReadonlySet<WorkspacePane> })[];
  rowDividers: RowDivider[];
  highlightEdge?: (pane?: WorkspacePane, edge?: DockEdge) => void;
  onClosePane?: (pane: WorkspacePane) => void;
}) {
  const pointer = useRef<{ start: number; ratio: number; span: number } | undefined>(undefined);
  const closeResizedPane = (event: PointerEvent<HTMLButtonElement>, pane: WorkspacePane) => {
    // Removing the divider prevents its lost-pointer-capture handler from clearing the resize state.
    pointer.current = undefined;
    event.currentTarget.closest('.chat-workspace')?.removeAttribute('data-resizing');
    highlightEdge?.();
    event.currentTarget.releasePointerCapture(event.pointerId);
    onClosePane?.(pane);
  };
  return <>
    {colDividers.map((d) => {
      const resize = (next: number, span: number, undo = false) => {
        const floor = span > 0 ? Math.min(0.5, CHAT_MIN_WIDTH / span) : 0;
        if (isChatPane(d.leftPane)) next = Math.max(next, floor);
        if (isChatPane(d.rightPane)) next = Math.min(next, 1 - floor);
        layout.apply({ ...layout.saved, grid: resizeGridColumn(layout.saved.grid, d.row, { left: d.leftPane, right: d.rightPane, open: d.open }, next) }, undo, undo);
      };
      return <button key={`col-${d.row}-${d.index}-${d.leftPane}-${d.rightPane}`} type="button" role="separator"
        aria-label={'Resize ' + paneLabels[d.leftPane] + ' and ' + paneLabels[d.rightPane]}
        aria-valuemin={15} aria-valuemax={85} aria-valuenow={Math.round(d.ratio * 100)}
        onPointerEnter={() => highlightEdge?.(d.rightPane, 'left')}
        onPointerLeave={(event) => { if (!event.currentTarget.hasPointerCapture(event.pointerId)) highlightEdge?.(); }}
        onFocus={() => highlightEdge?.(d.rightPane, 'left')} onBlur={() => highlightEdge?.()}
        aria-orientation="vertical" className="resizer split-pane-divider"
        style={{ left: d.x + '%', top: d.y + '%', height: d.h + '%' }}
        onPointerDown={(event) => {
          if (event.button !== 0) return;
          const bounds = event.currentTarget.parentElement?.getBoundingClientRect();
          if (!bounds?.width) return;
          event.currentTarget.closest('.chat-workspace')?.setAttribute('data-resizing', 'true');
          highlightEdge?.(d.rightPane, 'left');
          pointer.current = { start: event.clientX, ratio: d.ratio, span: bounds.width * d.span / 100 };
          event.currentTarget.setPointerCapture(event.pointerId);
        }}
        onPointerMove={(event) => {
          const start = pointer.current;
          if (!start || !event.currentTarget.hasPointerCapture(event.pointerId)) return;
          const next = start.ratio + (event.clientX - start.start) / start.span;
          if (next < 0.08 && d.leftPane !== 'chat') { closeResizedPane(event, d.leftPane); return; }
          if (next > 0.92 && d.rightPane !== 'chat') { closeResizedPane(event, d.rightPane); return; }
          resize(next, start.span);
        }}
        onLostPointerCapture={(event) => {
          if (pointer.current) layout.commit();
          pointer.current = undefined;
          if (!event.currentTarget.matches(':hover, :focus-visible')) highlightEdge?.();
          event.currentTarget.closest('.chat-workspace')?.removeAttribute('data-resizing');
        }}
        onKeyDown={(event) => {
          const direction = event.key === 'ArrowRight' ? 1 : event.key === 'ArrowLeft' ? -1 : 0;
          const span = (event.currentTarget.parentElement?.getBoundingClientRect().width ?? 0) * d.span / 100;
          if (direction) { event.preventDefault(); resize(d.ratio + direction * 0.03, span, true); }
          else if (event.key === 'Home') { event.preventDefault(); resize(0.5, span, true); }
        }} />;
    })}
    {rowDividers.map((d) => {
      const resize = (next: number, undo = false) => {
        layout.apply({ ...layout.saved, grid: resizeGridRow(layout.saved.grid, d.row, next) }, undo, undo);
      };
      return <button key={`row-${d.row}-${d.topPane}-${d.bottomPane}`} type="button" role="separator"
        aria-label={'Resize ' + paneLabels[d.topPane] + ' and ' + paneLabels[d.bottomPane]}
        aria-valuemin={15} aria-valuemax={85} aria-valuenow={Math.round(d.ratio * 100)}
        onPointerEnter={() => highlightEdge?.(d.bottomPane, 'top')}
        onPointerLeave={(event) => { if (!event.currentTarget.hasPointerCapture(event.pointerId)) highlightEdge?.(); }}
        onFocus={() => highlightEdge?.(d.bottomPane, 'top')} onBlur={() => highlightEdge?.()}
        aria-orientation="horizontal" className="resizer split-pane-divider"
        style={{ left: d.x + '%', top: d.y + '%', width: d.w + '%' }}
        onPointerDown={(event) => {
          if (event.button !== 0) return;
          const bounds = event.currentTarget.parentElement?.getBoundingClientRect();
          if (!bounds?.height) return;
          event.currentTarget.closest('.chat-workspace')?.setAttribute('data-resizing', 'true');
          highlightEdge?.(d.bottomPane, 'top');
          pointer.current = { start: event.clientY, ratio: d.ratio, span: bounds.height * d.span / 100 };
          event.currentTarget.setPointerCapture(event.pointerId);
        }}
        onPointerMove={(event) => {
          const start = pointer.current;
          if (!start || !event.currentTarget.hasPointerCapture(event.pointerId)) return;
          const next = start.ratio + (event.clientY - start.start) / start.span;
          if (next < 0.08 && d.topPane !== 'chat') { closeResizedPane(event, d.topPane); return; }
          if (next > 0.92 && d.bottomPane !== 'chat') { closeResizedPane(event, d.bottomPane); return; }
          resize(next);
        }}
        onLostPointerCapture={(event) => {
          if (pointer.current) layout.commit();
          pointer.current = undefined;
          if (!event.currentTarget.matches(':hover, :focus-visible')) highlightEdge?.();
          event.currentTarget.closest('.chat-workspace')?.removeAttribute('data-resizing');
        }}
        onKeyDown={(event) => {
          const direction = event.key === 'ArrowDown' ? 1 : event.key === 'ArrowUp' ? -1 : 0;
          if (direction) { event.preventDefault(); resize(d.ratio + direction * 0.03, true); }
          else if (event.key === 'Home') { event.preventDefault(); resize(0.5, true); }
        }} />;
    })}
  </>;
}
