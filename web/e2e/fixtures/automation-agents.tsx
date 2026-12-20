import { createRoot } from 'react-dom/client';
import { Automations } from '../../app-ui/screens/Automations';
import type { Source } from '../../app-ui/data/source';

const sent: Record<string, unknown>[] = [];
(window as unknown as { __sent: typeof sent }).__sent = sent;
const source = {
  kind: 'account', desktop: null,
  projects: async () => [], models: async () => [],
  command: async (request: Record<string, unknown>) => {
    sent.push(request);
    switch (request.type) {
      case 'generic_clis': return { type: 'generic_clis', clis: [
        { id: 'opencode', binary: 'opencode', name: 'OpenCode', installed: true },
        { id: 'aider', binary: 'aider', name: 'Aider', installed: true },
      ], profiles: [{ id: 'nightly', name: 'Nightly checks' }] };
      case 'ssh_targets': return { type: 'ssh_targets', targets: [], sessions: [], tunnels: [], checks: {} };
      case 'automation_jobs_list': return { type: 'automation_jobs_list', jobs: [] };
      case 'automation_runs_list': return { type: 'automation_runs_list', runs: [] };
      case 'project_trust_get': return { type: 'project_trust', trust: 'full' };
      case 'automation_job_create': return { type: 'automation_job_created', job: { ...request, id: 'job-1' } };
      default: throw new Error(`Unexpected command ${String(request.type)}`);
    }
  },
} as unknown as Source;
createRoot(document.getElementById('root')!).render(<Automations source={source} />);
