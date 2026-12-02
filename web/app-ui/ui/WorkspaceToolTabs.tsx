import { Select, SelectOption } from './Select';
import { useId, useRef, type CSSProperties, type ReactNode, type DragEvent } from 'react';
import { Icon } from './Icon';
import { moveTool, type DockEdge, type ToolName } from './workspace-layout';

const labels: Record<ToolName, string> = { file: 'File', diff: 'Diff', terminal: 'Terminal' };

export function WorkspaceToolTabs({ tools, order, active, activate, reorder, split, positions }: {
  tools: Partial<Record<ToolName, ReactNode>>;
  order: ToolName[];
  active: ToolName;
  activate: (tool: ToolName) => void;
  reorder: (order: ToolName[]) => void;
  split: boolean;
  positions?: Partial<Record<ToolName, CSSProperties>>;
}) {
  const id = useId();
  const buttons = useRef<Partial<Record<ToolName, HTMLButtonElement | null>>>({});
  const dragging = useRef<ToolName | null>(null);
  const visible = order.filter((tool) => tools[tool]);
  return <section className="workspace-tool-group" data-split={split} aria-label="Open tools">
    {visible.length > 1 && <div className="workspace-tool-tabs" role="tablist" aria-label="Open tools">
      {visible.map((tool, index) => <button type="button" className="workspace-tool-tab" key={tool} ref={(button) => { buttons.current[tool] = button; }}
        id={`${id}-tab-${tool}`} role="tab" aria-controls={`${id}-panel-${tool}`} aria-selected={tool === active}
        tabIndex={active === tool ? 0 : -1}
        draggable onDragStart={(event) => { dragging.current = tool; event.dataTransfer.setData('text/plain', labels[tool]); }}
        onDragEnd={() => { dragging.current = null; }}
        onDragOver={(event) => { if (dragging.current) event.preventDefault(); }}
        onDrop={(event) => {
          if (!dragging.current) return;
          event.preventDefault();
          reorder(moveTool(order, dragging.current, tool));
          dragging.current = null;
        }}
        onClick={() => activate(tool)}
        onKeyDown={(event) => {
          const offset = event.key === 'ArrowLeft' ? -1 : event.key === 'ArrowRight' ? 1 : 0;
          const next = event.key === 'Home' ? visible[0] : event.key === 'End' ? visible.at(-1)
            : offset ? visible[(index + offset + visible.length) % visible.length] : undefined;
          if (!next) return;
          event.preventDefault();
          if (event.altKey) reorder(moveTool(order, tool, next));
          else { activate(next); buttons.current[next]?.focus(); }
        }}>{labels[tool]}</button>)}
    </div>}
    <div className="workspace-tool-body">
    {visible.map((tool) => <div className="workspace-tool-panel" key={tool} data-pane={tool} style={positions?.[tool]} data-inactive={tool !== active}
      role={visible.length > 1 ? 'tabpanel' : undefined}
      aria-labelledby={visible.length > 1 ? `${id}-tab-${tool}` : undefined}
      id={`${id}-panel-${tool}`}>{tools[tool]}</div>)}
    </div>
  </section>;
}

export function WorkspaceToolControls({ dock, split, multiple, onDock, onSplit, onDragDock }: {
  dock: DockEdge; split: boolean; multiple: boolean;
  onDock: (edge: DockEdge) => void; onSplit: () => void; onDragDock: (active: boolean) => void;
}) {
  const control = useRef<HTMLDetailsElement>(null);
  const trigger = useRef<HTMLElement>(null);
  return <details className="workspace-tool-controls" ref={control} onKeyDown={(event) => {
    if (event.key === 'Escape' && control.current?.open) {
      event.stopPropagation();
      control.current.open = false;
      trigger.current?.focus();
    }
  }}>
    <summary ref={trigger} className="icon-btn" aria-label="Tool layout" title="Tool layout" draggable
      onDragStart={(event: DragEvent) => {
        if (control.current) control.current.open = false;
        event.dataTransfer.setData('application/x-gnomcode-tool-dock', 'tools');
        event.dataTransfer.effectAllowed = 'move';
        onDragDock(true);
      }} onDragEnd={() => onDragDock(false)}><Icon name="layout" size={16} /></summary>
    <div className="workspace-tool-control-menu">
      <label className="workspace-tool-dock">Dock tools
        <Select aria-label="Dock tools" value={dock} onValueChange={(nextValue) => onDock(nextValue as DockEdge)}>
          <SelectOption value="left">Left</SelectOption><SelectOption value="right">Right</SelectOption>
          <SelectOption value="top">Top</SelectOption><SelectOption value="bottom">Bottom</SelectOption>
        </Select>
      </label>
      {multiple && <button type="button" className="btn" aria-pressed={split} onClick={onSplit}>
        {split ? 'Group as tabs' : 'Split tools'}
      </button>}
    </div>
  </details>;
}
