import { createRoot } from 'react-dom/client';
import { Tasks } from '../../app-ui/screens/Tasks';
import type { Source } from '../../app-ui/data/source';

// Tasks as a paired phone runs it: no desktop API, everything through Remote commands.
const sent: Array<Record<string, unknown>> = [];
(window as unknown as { __sent: typeof sent }).__sent = sent;
const links: Record<string, unknown> = {};

const ISSUE = { key: 'ENG-42', summary: 'Fix login timeout', description: 'Retry after 30s.', status: 'In Progress', project_key: 'ENG', url: 'https://acme.atlassian.net/browse/ENG-42', issue_type: 'Bug', assignee: 'Ada Lovelace' };

const phone = {
  kind: 'account',
  desktop: null,
  models: async () => [],
  launch: async (agent: string, folder: string) => { sent.push({ type: 'launch', agent, folder }); return 'chat-1'; },
  send: async (id: string, text: string) => { sent.push({ type: 'send', id, text }); },
  command: async (request: Record<string, unknown>) => {
    sent.push(request);
    switch (request.type) {
      case 'ssh_targets': return { type: 'ssh_targets', targets: [], sessions: [], tunnels: [], checks: {} };
      case 'jira_issues': return { type: 'jira_issues', jql: 'x', issues: [ISSUE] };
      case 'jira_link': {
        const id = String(request.session_id);
        if (request.issue) links[id] = request.issue;
        return { type: 'jira_link', issue: links[id] ?? null };
      }
      default: throw new Error(`unexpected ${String(request.type)}`);
    }
  },
} as unknown as Source;

createRoot(document.getElementById('root')!).render(
  <Tasks source={phone} projects={[{ id: 'p1', name: 'app', folder: '/home/ada/app', archived: false }]} chats={[]} initialProvider="jira"
    onOpenChat={(id) => sent.push({ type: 'opened', id })} onOpenSettings={() => {}} onNotice={() => {}} />,
);
