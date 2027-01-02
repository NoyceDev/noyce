import { createRoot } from 'react-dom/client';
import { DiffView } from '../../app-ui/ui/DiffView';
import { Icon } from '../../app-ui/ui/Icon';
import { PaneDragHandle } from '../../app-ui/ui/WorkspaceLayout';
import { WorkspaceToolControls } from '../../app-ui/ui/WorkspaceToolTabs';
import type { Change, Source } from '../../app-ui/data/source';

// The diff pane as the workspace shows it, with the controls the workspace puts in its header
// (drag handle, pin, tool layout), in a box the spec sets the width of.
const patch = '@@ -1,3 +1,3 @@\n const x = 1;\n-const y = 2;\n+const y = 3;\n export { x, y };\n';
const params = new URLSearchParams(location.search);
const file = params.get('file') ?? 'crates/daemon/src/routes/session_changes.rs';
const count = Number(params.get('files') ?? 12);
const changes: Change[] = Array.from({ length: count }, (_, i) => ({
  file: i === 0 ? file : `src/other-${i}.ts`, added: 1234, removed: 567, patch,
  ...(i === 0 && params.has('renamed') ? { git: { state: 'renamed', staged: false, unstaged: true, oldPath: 'crates/daemon/src/routes/changes.rs', binary: false } } : {}),
}));
const source = {
  command: async (request: { type: string }) => ({ type: request.type, comments: [], diff: '' }),
} as unknown as Source;
const none = () => undefined;

createRoot(document.getElementById('root')!).render(
  <div className="chat-workspace" data-split-tree="false" style={{ display: 'flex', height: 480 }}>
    <div id="stage" className="workspace-tool-panel" data-pane="diff" style={{ flex: 'none', width: 900 }}>
      <DiffView source={source} sessionId="fixture" change={changes[0]} changes={changes} onSelectChange={none} width={560} onClose={none}
        layoutControl={<>
          <PaneDragHandle pane="diff" />
          <button type="button" className="pane-pin-btn" aria-pressed={false} title="Pin this pane to fixture" aria-label="Pin this pane to fixture"><Icon name="pin" size={13} /></button>
          <WorkspaceToolControls dock="right" split={false} multiple={false} onDock={none} onSplit={none} onDragDock={none} />
        </>} />
    </div>
  </div>,
);
