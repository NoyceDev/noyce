import { createRoot } from 'react-dom/client';
import { TerminalPane } from '../../app-ui/screens/ChatTools';
import { WorkersPane } from '../../app-ui/shell/WorkersPane';
import { Icon } from '../../app-ui/ui/Icon';
import { PaneDragHandle } from '../../app-ui/ui/WorkspaceLayout';
import { WorkspaceToolControls } from '../../app-ui/ui/WorkspaceToolTabs';
import type { Chat, Source } from '../../app-ui/data/source';

// A terminal pane or the Workers pane as the workspace shows it, with the controls the workspace puts
// in its header, in a box (#stage) as wide as the page until the spec sets its width. `?pane=` is
// shell (a workspace shell: New terminal and End shell), agent (the agent's own terminal) or workers
// (two running and one paused: Pause all and Resume all).
const pane = new URLSearchParams(location.search).get('pane') ?? 'shell';
const chat = { id: 'fixture', title: 'Fixture', project: 'noyce-console', agent: 'claude-code', provider: 'claude-code', workspace: 'C:/work/noyce-console' } as unknown as Chat;
const worker = (id: string, state: string) => ({
  id, lead_id: 'fixture', agent: 'codex', agent_name: 'Codex', provider: 'codex', task: `Task ${id}`, session_id: `chat-${id}`, state,
  started_at: '2027-01-02T10:00:00Z', last_output_at: '2027-01-02T10:01:00Z', last_line: 'Reading files', steps: [], worktree_path: `C:/work/wt-${id}`,
});
const answers: Record<string, object> = {
  workers_list: { workers: [worker('a', 'running'), worker('b', 'running'), worker('c', 'paused')], agents: [], auto_merge: false },
  orchestration_list: { plans: [] },
  turns_list: { turns: [] },
  terminal_shells: { shells: [], default: '' },
};
const source = {
  command: async (request: { type: string }) => ({ type: request.type, ...answers[request.type] }),
  models: async () => [],
} as unknown as Source;
const none = () => undefined;
const controls = (
  <>
    <PaneDragHandle pane="terminal" />
    <button type="button" className="pane-pin-btn" aria-pressed={false} title="Pin this pane to fixture" aria-label="Pin this pane to fixture"><Icon name="pin" size={13} /></button>
    <WorkspaceToolControls dock="right" split={false} multiple={false} onDock={none} onSplit={none} onDragDock={none} />
  </>
);

createRoot(document.getElementById('root')!).render(
  <div className="chat-workspace" data-split-tree="false" style={{ display: 'flex', height: 480 }}>
    {pane === 'workers'
      ? <div id="stage" style={{ display: 'flex', flex: 1, minWidth: 0 }}><WorkersPane source={source} chat={chat} position={{ flex: 1 }} layoutControl={<PaneDragHandle pane="workers" />} onClose={none} onOpenChat={none} /></div>
      : <div id="stage" className={`workspace-tool-panel${pane === 'shell' ? ' instance-pane' : ''}`} data-pane="terminal" style={{ flex: 1, minWidth: 0 }}>
        {pane === 'shell'
          ? <TerminalPane source={source} chat={chat} workspace terminalId="shell-2" label="Terminal 2" onNew={none} onClose={none} onEnded={none} layoutControl={controls} />
          : <TerminalPane source={source} chat={chat} onClose={none} layoutControl={controls} />}
      </div>}
  </div>,
);
