import { createRoot } from 'react-dom/client';
import { SignInSync } from '../../app-ui/screens/SignInSync';
import type { Source } from '../../app-ui/data/source';

// Sign-in sync with two hosts named alike: approving one takes the code typed from its screen.
// Turning an agent off fails, and `__holdReads` keeps background reads from answering.
const GOOD = 'ab12cd34ef560789aa00';
const requests: Record<string, unknown>[] = [];
const page = window as unknown as { __requests: typeof requests; __holdReads?: boolean };
page.__requests = requests;
const approved = new Set<unknown>();

const view = () => ({
  type: 'credential_sync', enabled: true, read_only: false, withdrawing: false,
  fingerprint: '1234 5678 9abc def0 1234',
  agents: [{ id: 'codex', name: 'Codex', on: true, available: true, note: 'In step.' }],
  hosts: [
    { id: 'b'.repeat(32), name: 'dev-vm', items: ['codex'], approved: approved.has('b'.repeat(32)), since: '2026-12-01T09:30:00Z', same_name: true },
    { id: 'c'.repeat(32), name: 'dev-vm', items: ['codex'], approved: approved.has('c'.repeat(32)), since: '2026-12-18T08:00:00Z', same_name: true },
  ],
  machines: [],
});

const source = {
  kind: 'local',
  desktop: null,
  command: (request: Record<string, unknown>) => {
    if (request.type === 'ssh_targets') return Promise.resolve({ type: 'ssh_targets', targets: [], sessions: [], tunnels: [], checks: {} });
    requests.push(request);
    if (request.action === 'approve') {
      if (request.code !== GOOD) return Promise.reject(new Error('That code does not match dev-vm. Type the code dev-vm shows as its own under Sign-in sync.'));
      approved.add(request.host_id);
    }
    if (request.action === 'set') return Promise.reject(new Error('Could not save sign-in sync.'));
    if (!request.action && page.__holdReads) return new Promise(() => {});
    return Promise.resolve(view());
  },
} as unknown as Source;

createRoot(document.getElementById('root')!).render(<SignInSync source={source} />);
