import { createRoot } from 'react-dom/client';
import { SignInSync } from '../../app-ui/screens/SignInSync';
import { CommandError, type Source } from '../../app-ui/data/source';

// Sign-in sync with each answer held until the test releases it, to land them out of order.
type Held = { request: Record<string, unknown>; answer: (enabled: boolean) => void; fail: (message: string) => void };
const held: Held[] = [];
(window as unknown as { __held: Held[] }).__held = held;

const view = (enabled: boolean) => ({ type: 'credential_sync', enabled, read_only: false, withdrawing: false, agents: [], hosts: [], machines: [] });

const source = {
  kind: 'local',
  desktop: null,
  command: (request: Record<string, unknown>) => {
    if (request.type === 'ssh_targets') return Promise.resolve({ type: 'ssh_targets', targets: [], sessions: [], tunnels: [], checks: {} });
    return new Promise((resolve, reject) => held.push({ request, answer: (enabled) => resolve(view(enabled)), fail: (message) => reject(new CommandError({ type: 'error', message })) }));
  },
} as unknown as Source;

createRoot(document.getElementById('root')!).render(<SignInSync source={source} />);
