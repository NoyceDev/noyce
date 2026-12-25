import { createRoot } from 'react-dom/client';
import { JakeProjects } from '../../app-ui/screens/JakeProjects';
import type { Source } from '../../app-ui/data/source';

// Settings > Jake > Projects ready, on a computer that answers like the real one. ?start= says how
// it is there: ready, waits, alone, old (a Noyce that does not know the question) or empty.
const start = new URLSearchParams(location.search).get('start') ?? 'ready';
const requests: Record<string, unknown>[] = [];
(window as unknown as { __requests: typeof requests }).__requests = requests;

const at = (name: string) => ({ name, remote: `https://github.com/acme/${name}.git`, folder: `/home/somebody-with-a-long-name/noyce/repos/github.com/acme-international-holding/${name}`, note: null as string | null });
let on = true;
let copies = start === 'ready' || start === 'waits' ? [at('shop'), at('api'), at('site')] : [];
let missing = start === 'ready' ? [
  { name: 'films', remote: 'https://github.com/acme/films.git', why: 'It is larger than 2 GB, so Noyce does not copy it. Clone it on that computer if Jake should work on it there.', large: true },
  { name: 'secret', remote: 'https://github.com/acme/secret.git', why: 'Noyce is not signed in to GitHub. Sign in under Settings, Connections, then press Retry.', large: false },
] : [];
const view = () => ({
  type: 'jake_projects', computer: 'flex-pilot-vcn', several: start !== 'alone', on, here: start !== 'empty', bytes: copies.length * 410_000_000,
  copies, missing: on ? missing : [], doing: null, waits: on && start === 'waits' ? 'Waits until this computer is plugged in.' : null,
});

const source = {
  kind: 'local', desktop: null,
  command: (request: Record<string, unknown>) => {
    requests.push(request);
    if (start === 'old') return Promise.reject(new Error('Jake does not know that request.'));
    if (request.do === 'on') { on = true; copies = copies.map((it) => ({ ...it, note: null })); }
    if (request.do === 'off') on = false;
    if (request.do === 'remove') { on = false; copies = [{ ...at('api'), note: 'It has commits that were not pushed.' }]; }
    if (request.do === 'again') missing = missing.filter((it) => it.remote !== request.remote);
    return Promise.resolve(view());
  },
} as unknown as Source;

createRoot(document.getElementById('root')!).render(<JakeProjects source={source} />);
