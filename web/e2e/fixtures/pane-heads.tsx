import { createRoot } from 'react-dom/client';
import type { ReactNode } from 'react';
import { ChatPane } from '../../app-ui/screens/Chat';
import { TerminalPane } from '../../app-ui/screens/ChatTools';
import { WorkersPane } from '../../app-ui/shell/WorkersPane';
import { AgentGraphPane } from '../../app-ui/ui/AgentGraphPane';
import { BrowserPane } from '../../app-ui/ui/BrowserPane';
import { Icon } from '../../app-ui/ui/Icon';
import { PluginPane } from '../../app-ui/ui/PluginPane';
import { PrTab } from '../../app-ui/ui/PrTab';
import { SideChatStatus } from '../../app-ui/ui/SideChat';
import { TaskOutputPane } from '../../app-ui/ui/TaskOutput';
import { PaneDragHandle } from '../../app-ui/ui/WorkspaceLayout';
import { WorkspaceToolControls } from '../../app-ui/ui/WorkspaceToolTabs';
import type { Chat, Source } from '../../app-ui/data/source';

// One workspace pane as the workspace shows it, with the controls the workspace puts in its header,
// in a box (#stage) as wide as the page until the spec sets its width. `?pane=` says which:
// shell (a workspace shell: New terminal and End shell), agent (the agent's own terminal), workers
// (two running and one paused: Pause all and Resume all), chat (another chat as a pane), side (a side
// chat that is starting), browser (with a named profile), graph (the agent graph of a chat), pr (a
// pull request), prnew (a new pull request), plugin (a plugin's panel) or task (a background task).
const pane = new URLSearchParams(location.search).get('pane') ?? 'shell';
const chat = {
  id: 'fixture', title: 'Rework the checkout flow for saved addresses', project: 'noyce-console', agent: 'claude-code', provider: 'claude-code',
  workspace: 'C:/work/noyce-console', state: 'working', lastAt: '2027-01-02T10:00:00Z', subagents: [], managed: true, profileId: 'client-acme-staging',
} as unknown as Chat;
const worker = (id: string, state: string) => ({
  id, lead_id: 'fixture', agent: 'codex', agent_name: 'Codex', provider: 'codex', task: `Task ${id}`, session_id: `chat-${id}`, state,
  started_at: '2027-01-02T10:00:00Z', last_output_at: '2027-01-02T10:01:00Z', last_line: 'Reading files', steps: [], worktree_path: `C:/work/wt-${id}`,
});
const node = (id: string, kind: string, rank: number, parent: string | undefined, over: Record<string, unknown> = {}) => ({ id, kind, rank, parent, title: id, subtitle: '', status: 'done', ...over });
const nodes = [
  node('task', 'task', 0, undefined, { title: 'Your request', input: 'Add saved addresses to checkout.' }),
  node('chat', 'chat', 1, 'task', { title: chat.title, started_at: '2026-12-02T11:00:00Z', status: 'needs_you' }),
  node('s1', 'session', 2, 'chat', { title: 'Claude Code', agent: 'claude-code', session_id: 'cc-1', stats: { turns: 2, tools: 3, skills: 1, mcp: 0, files_changed: 1, duration_ms: 120000, cost_usd: 0.25, cost_trust: 'estimated', error_count: 0 } }),
  node('worker', 'worker', 2, 'chat', { title: 'Check keyboard navigation' }),
  node('sub', 'subagent', 3, 's1', { title: 'Write picker keyboard tests', status: 'working', session_id: 'sub-1' }),
  node('s2', 'session', 2, 'chat', { title: 'Codex', agent: 'codex', status: 'needs_you', session_id: 'cx-1', stats: { turns: 1, tools: 2, skills: 0, mcp: 0, files_changed: 1, duration_ms: 60000, cost_trust: 'unknown', error_count: 1 } }),
  node('perm', 'permission', 3, 's2', { title: 'Permission: shell', status: 'needs_you', approval_id: 'ap-1', input: 'npm run e2e' }),
];
const answers: Record<string, object> = {
  workers_list: { workers: [worker('a', 'running'), worker('b', 'running'), worker('c', 'paused')], agents: [], auto_merge: false },
  orchestration_list: { plans: [] },
  turns_list: { turns: [] },
  terminal_shells: { shells: [], default: '' },
  agent_graph: { scope: 'chat', revision: 'r1', nodes, edges: nodes.filter((n) => n.parent).map((n) => ({ from: n.parent, to: n.id, kind: 'flow' })), counts: {}, truncated: false, more_chats: 0, expand_step: 40 },
  pr_review_view: { pr: {
    forge: 'github', number: 512, title: 'feat(daemon): add the pull request loop and its checks', body: 'Summary', url: 'https://github.com/org/repo/pull/512', state: 'OPEN', is_draft: false,
    author: 'me', head_branch: 'feat/pr-child', base_branch: 'main', mergeable: 'MERGEABLE', review_decision: null, checks: [], reviews: [], comments: [], threads: [], notes: [], viewer: 'me',
    capabilities: Object.fromEntries(['approve', 'request_changes', 'comment', 'ready', 'draft', 'merge', 'close', 'reopen', 'failing_logs'].map((k) => [k, { available: true, reason: null }])),
  } },
  git_pr_status: { branch: 'feat/a-long-branch-name-for-the-checkout', remote: 'origin', base: 'main', forge: 'github', existing_pr: null },
  git_branches: { branches: ['main'], current: 'feat/a-long-branch-name-for-the-checkout' },
  task_output: { text: 'compiled\n', line: '', cut: false, task: { id: 'task-1', state: 'running', elapsed_seconds: 12 } },
};
// Whatever else a pane reads has nothing in it.
const empty = async () => [];
const nothing = async () => null;
const source = {
  // On the desktop, so the chat pane has its Share button. Settings read through it come back empty.
  kind: 'local', desktop: { get: async () => ({}), post: async () => ({}), put: async () => ({}), del: async () => ({}) },
  command: async (request: { type: string }) => ({ type: request.type, ...answers[request.type] }),
  chats: async () => [chat], limits: empty, messages: empty, models: empty, changes: empty, queue: empty, approvals: empty, projects: empty,
  userName: nothing, suggestion: nothing, chooseFolder: nothing,
} as unknown as Source;
const none = () => undefined;
const never = async () => false;
const pin = <button type="button" className="pane-pin-btn" aria-pressed={false} title="Pin this pane to fixture" aria-label="Pin this pane to fixture"><Icon name="pin" size={13} /></button>;
const controls = (
  <>
    <PaneDragHandle pane="terminal" />
    {pin}
    <WorkspaceToolControls dock="right" split={false} multiple={false} onDock={none} onSplit={none} onDragDock={none} />
  </>
);
const fills = { flex: 1, minWidth: 0 };
// The terminal is in a box of the workspace; the other panes are themselves the box the workspace places.
const panes: Record<string, () => ReactNode> = {
  shell: () => <TerminalPane source={source} chat={chat} workspace terminalId="shell-2" label="Terminal 2" onNew={none} onClose={none} onEnded={none} layoutControl={controls} />,
  agent: () => <TerminalPane source={source} chat={chat} onClose={none} layoutControl={controls} />,
  workers: () => <WorkersPane source={source} chat={chat} position={fills} layoutControl={<PaneDragHandle pane="workers" />} onClose={none} onOpenChat={none} />,
  chat: () => <ChatPane paneId="chat:fixture" source={source} chat={chat} limits={[]} position={fills} onOpenMain={none} onClose={none} onOpenPreview={none} onOpenBrowser={none} onOpenTerminal={none} onOpenTask={none} />,
  side: () => <SideChatStatus side={{ key: 'side-1', main: chat, quote: 'a quote', status: 'starting' }} paneId="chat:side-1" position={fills} dragHandle={<PaneDragHandle pane="chat:side-1" />} onRetry={none} onClose={none} />,
  browser: () => <BrowserPane paneId="b1" initialUrl="" source={source} chat={chat} onClose={none} layoutControl={<><PaneDragHandle pane="browser:b1" />{pin}</>} />,
  graph: () => <AgentGraphPane source={source} target="fixture" title={chat.title} paneId="graph:fixture" position={fills} layoutControl={<PaneDragHandle pane="graph:fixture" />} onClose={none} onOpenChat={none} onOpenGraph={none} onOpenDiff={none} onToast={none} />,
  pr: () => <PrTab number={512} source={source} chat={chat} paneId="pr:512" position={fills} layoutControl={<PaneDragHandle pane="pr:512" />} onClose={none} onSendToAgent={never} onToast={none} onCreated={none} />,
  prnew: () => <PrTab number="new" source={source} chat={chat} paneId="pr:new" position={fills} layoutControl={<PaneDragHandle pane="pr:new" />} onClose={none} onSendToAgent={never} onToast={none} onCreated={none} />,
  plugin: () => <PluginPane panel={{ key: 'p1', plugin: 'notes', plugin_name: 'Release notes helper', id: 'panel', title: 'Release notes', permissions: [] }} chat={chat} source={source} position={fills} onClose={none} layoutControl={<PaneDragHandle pane="plugin:p1" />} />,
  task: () => <TaskOutputPane paneId="task:1" source={source} chatId="fixture" taskId="task-1" label="npm run build:watch in web" position={fills} layoutControl={<PaneDragHandle pane="task:1" />} onClose={none} />,
};
const boxed = pane === 'shell' || pane === 'agent' || pane === 'browser';
// What the workspace calls the box, and on a phone shows it by.
const boxName = pane === 'browser' ? 'browser:b1' : 'terminal';

createRoot(document.getElementById('root')!).render(
  <div className="chat-workspace" data-split-tree="false" style={{ display: 'flex', height: 480 }}>
    <div id="stage" className={boxed ? `workspace-tool-panel${pane === 'agent' ? '' : ' instance-pane'}` : undefined} data-pane={boxed ? boxName : undefined} style={{ display: 'flex', ...fills, ...(boxed ? { '--pane-mobile-display': 'flex' } : {}) }}>
      {panes[pane]()}
    </div>
  </div>,
);
