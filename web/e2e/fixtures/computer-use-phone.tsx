import { createRoot } from 'react-dom/client';
import type { Source } from '../../app-ui/data/source';
import { Settings } from '../../app-ui/screens/Settings';

// Settings on a phone, over a computer that answers as the real one does: a phone may look, turn
// computer use off and take a permission away, and nothing else. ?off=1 starts with it off. Of
// the two settings that ask less, every app is on and the step questions are still asked.
// ?local=1 is the page on the computer itself, which may turn both on; there they start off.
const local = Boolean(new URLSearchParams(location.search).get('local'));
const requests: Record<string, unknown>[] = [];
(window as unknown as { __requests: typeof requests }).__requests = requests;

const LONG_APP = 'com.example.averylongprogramnamewithnospacesorhyphensinit.helperservice';
const grant = (app: string, level: string) => ({ app, grantee: 'agents', level, scope: { kind: 'always' }, granted_at: '2027-01-01T10:00:00Z' });
let features: Record<string, boolean> = { agent_tools_enabled: true, agent_desktop_control_enabled: !new URLSearchParams(location.search).get('off') };
let access = {
  type: 'desktop_access', available: true, show_pointer: true, allow_all: !local, skip_step_questions: false,
  grants: [grant('notepad.exe', 'full'), grant(LONG_APP, 'view'), grant(LONG_APP, 'click')],
  sensitive: ['outlook.exe', LONG_APP],
  routines: [{ name: 'proxy_on_for_the_office_network_and_the_vpn_at_home', app: LONG_APP, params: ['address', 'port'], steps: 4, created_at: '2027-01-01T10:00:00Z' }],
};

const source = {
  kind: local ? 'local' : 'account', desktop: null,
  command: async (request: Record<string, unknown>) => {
    requests.push(request);
    switch (request.type) {
      case 'desktop_access': return access;
      case 'desktop_grant_remove':
        access = { ...access, grants: access.grants.filter((it) => it.app !== request.app) };
        return { type: 'desktop_ack' };
      case 'desktop_allow_all_set': case 'desktop_step_questions_set':
        // A phone takes a permission away, and never gives one.
        if (request.on !== false && !local) throw new Error('Use Noyce on the computer to change this.');
        access = { ...access, [request.type === 'desktop_allow_all_set' ? 'allow_all' : 'skip_step_questions']: request.on === true };
        return { type: 'desktop_ack' };
      case 'features.get': return { type: 'features', features };
      case 'features.set': {
        // Turned on at the computer only.
        const asked = request.features as Record<string, boolean>;
        features = { ...asked, agent_desktop_control_enabled: asked.agent_desktop_control_enabled && features.agent_desktop_control_enabled };
        return { type: 'features', features };
      }
      default: throw new Error('Use Noyce on the computer to change this.');
    }
  },
} as unknown as Source;

createRoot(document.getElementById('root')!).render(<Settings source={source} onClose={() => undefined} />);
