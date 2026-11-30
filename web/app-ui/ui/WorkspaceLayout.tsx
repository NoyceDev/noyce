import { useEffect, useId, useRef, useState, type PointerEvent } from 'react';
import { Icon } from './Icon';
import { defaultLayout, dockOverview, readLayout, readNamedLayouts, readToolDock, readToolOrder, type DockEdge, type ToolLayout } from './workspace-layout';

const edges: DockEdge[] = ['left', 'right', 'top', 'bottom'];
const presets: { label: string; edge: DockEdge; ratio: number }[] = [
  { label: 'Chat first', edge: 'right', ratio: 0.3 },
  { label: 'Overview left', edge: 'left', ratio: 0.3 },
  { label: 'Stacked', edge: 'bottom', ratio: 0.35 },
];

function loadLayout(workspace: string, key: string) {
  const layout = readLayout(localStorage.getItem(key));
  if (layout.version === 2) return layout;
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
  const setDock = (next: DockEdge, nextRatio = ratio) => apply({ ...saved, tree: dockOverview(next, nextRatio).tree });
  const setTools = (update: Partial<ToolLayout>) => apply({ ...saved, version: 2, tools: { ...tools, ...update } });
  const reset = () => apply({ ...defaultLayout, version: 2 });
  const savePreset = (name: string) => {
    const next = [...named, { name, layout: saved }];
    try { localStorage.setItem(presetsKey, JSON.stringify(next)); }
    catch { setSaveError(true); return false; }
    setNamed(next);
    setSaveError(false);
    return true;
  };
  return { edge, ratio, maximized, setMaximized, dragging, setDragging, setDock, saveError, named, saved, apply, savePreset, tools, setTools, reset };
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
