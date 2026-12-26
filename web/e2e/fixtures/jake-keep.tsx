import { useState } from 'react';
import { createRoot } from 'react-dom/client';
import type { JakeMachines } from '../../app-ui/data/jake';
import type { Source } from '../../app-ui/data/source';
import { JakeKeep } from '../../app-ui/screens/JakeKeep';

// Settings > Jake while two of him met or he is moving. ?start= is which, copy, moving, none or
// phone; ?fails=1 answers with an error.
const query = new URLSearchParams(location.search);
const start = query.get('start') ?? 'which';
const requests: Record<string, unknown>[] = [];
(window as unknown as { __requests: typeof requests }).__requests = requests;

const source = {
  kind: start === 'phone' ? 'account' : 'local', desktop: null,
  command: (request: Record<string, unknown>) => {
    requests.push(request);
    return query.get('fails') ? Promise.reject(new Error('Noyce cannot reach your account. Check the connection.')) : Promise.resolve({ machines: {} });
  },
} as unknown as Source;

function Page() {
  const [machines, setMachines] = useState<JakeMachines>({
    choose: start === 'which' || start === 'phone' ? 'which' : start === 'copy' ? 'copy' : null,
    progress: start === 'moving' ? { done: 1200, of: 4350 } : null,
  });
  return <JakeKeep source={source} machines={machines} onState={(state) => setMachines(state.machines ?? {})} />;
}
createRoot(document.getElementById('root')!).render(<Page />);
