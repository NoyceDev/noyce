import { createRoot } from 'react-dom/client';
import { ResumeOnReset } from '../../app-ui/ui/ResumeOnReset';
import type { Source, Connection } from '../../app-ui/data/source';
let feedback: unknown = JSON.parse(localStorage.getItem('resume') || 'null');
let fail = false;
let release: (() => void) | undefined;
const listeners = new Set<() => void>();
const connection: { state: Connection['state']; desktopName: string; onChange: (fn: () => void) => () => boolean } = { state: 'ready', desktopName: 'test', onChange: (fn: () => void) => { listeners.add(fn); return () => listeners.delete(fn); } };
const source = { kind: 'account', connection: connection as Connection, command: async (req: Record<string, unknown>) => {
  if (req.type === 'schedules') return { resume: feedback, resume_supported: true };
  await new Promise<void>((resolve) => { release = resolve; });
  if (fail) throw new Error('No fresh known exhausted quota is available. Refresh Limits, then retry.');
  feedback = req.enabled ? { state: 'waiting', message: 'Resume armed. Waiting for the limit reset.', eligible_after: '2026-12-22T00:00:00Z' } : { state: 'cancelled', message: 'Resume cancelled.' };
  localStorage.setItem('resume', JSON.stringify(feedback));
  return { resume: feedback };
} } as unknown as Source;
Object.assign(window, {
  ack: () => release?.(),
  fail: () => { fail = true; },
  transition: (state: string, message: string) => { feedback = { state, message }; window.dispatchEvent(new Event('noyce:resume-changed')); },
  reconnect: () => { connection.state = 'ready'; listeners.forEach((fn) => fn()); },
  disconnect: () => { connection.state = 'offline'; listeners.forEach((fn) => fn()); },
});
createRoot(document.getElementById('fixture')!).render(<ResumeOnReset source={source} sessionId="chat" offer />);
