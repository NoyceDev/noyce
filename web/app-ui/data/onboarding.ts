// Where first-run setup reads its live checks and keeps its progress. The desktop answers every
// check; the demo answers with fixed sample results and says so, because it checks nothing.
import type { Source } from './source';
import { LEGACY_KEYS, parseState, type OnboardingState, type PhoneStatus, type ProviderStatus, type TerminalAgent } from '../ui/setup-flow';
import { isRemoteProject, placeOf, type Place } from './new-chat-place';

export interface OnboardingBackend {
  /** True for the website demo: results are samples and nothing is checked or changed. */
  readonly demo: boolean;
  /** Live per-agent checks (`GET onboarding/status`), on this computer or inside a WSL distro. */
  status(distro?: string | null): Promise<ProviderStatus[]>;
  /** Terminal agents Noyce knows how to find, on this computer or inside a running WSL distro. */
  terminalAgents(distro?: string | null): Promise<TerminalAgent[]>;
  /** Where this desktop's projects live, most recent first: a WSL distro, or null for this computer. */
  projectPlaces(): Promise<(string | null)[]>;
  /** The WSL distro a folder lives in, as the desktop names it; null for this computer or when it cannot say. */
  distroOf(folder: string): Promise<string | null>;
  /** Calls `fn` when chats, projects or their messages change (history read late, say). */
  onProjectsMayChange(fn: () => void): () => void;
  /**
   * Saved progress, whether Noyce itself was used here before, and whether any agent can start a
   * chat on this computer, in a WSL distro that holds a project or on an SSH machine (null when unknown).
   */
  load(): Promise<{ state: OnboardingState | null; noyceUsed: boolean | null; legacy: boolean; usable: boolean | null }>;
  save(state: OnboardingState): Promise<void>;
  phone(): Promise<PhoneStatus>;
  enablePhoneAccess(): Promise<PhoneStatus>;
  /** Which chats phones show: every one, or only the picked ones. */
  showChats(all: boolean): Promise<PhoneStatus>;
  /** Whether the desktop alerts when an agent needs you. */
  notifications(): Promise<boolean>;
  enableNotifications(): Promise<boolean>;
  /** Whether any project has a trust level saved. */
  trustChosen(): Promise<boolean>;
}

const LOCAL_KEY = 'noyce-onboarding-v3';

function distroIn(place: Place): string | null {
  return place.kind === 'wsl' ? place.distro : null;
}

function legacyFlag(): boolean {
  try { return LEGACY_KEYS.some((key) => localStorage.getItem(key) !== null); } catch { return false; }
}

function localCopy(): OnboardingState | null {
  try { return parseState(JSON.parse(localStorage.getItem(LOCAL_KEY) || 'null')); } catch { return null; }
}

/** Setup for the desktop app and the browser console, both talking to this computer's Noyce. */
export function desktopBackend(source: Source): OnboardingBackend | null {
  const api = source.desktop;
  if (source.kind !== 'local' || !api) return null;
  const readPhone = async (): Promise<PhoneStatus> => {
    const [session, devices, toggle] = await Promise.all([
      api.get<{ paired?: boolean; email?: string | null }>('auth/session'),
      api.get<{ account_access?: boolean; devices?: unknown[] }>('remote/devices'),
      api.get<{ share_all?: boolean | null }>('remote/toggle'),
    ]);
    return { signedIn: Boolean(session.paired), email: session.email ?? null, access: Boolean(devices.account_access), devices: Array.isArray(devices.devices) ? devices.devices.length : 0, shareAll: toggle.share_all ?? null };
  };
  const readNotify = async (): Promise<Record<string, unknown>> => {
    const reply = await source.command({ type: 'notification_settings' }, 'notification_settings', 8000);
    return (reply.settings as Record<string, unknown>) || {};
  };
  return {
    demo: false,
    async status(distro) {
      const reply = await api.get<{ providers?: ProviderStatus[] }>(`onboarding/status${distro ? `?distro=${encodeURIComponent(distro)}` : ''}`);
      return Array.isArray(reply.providers) ? reply.providers : [];
    },
    async projectPlaces() {
      // The daemon names each project's place (noyce_core::place); most recent first, each once.
      const projects = await source.projects();
      return [...new Set(projects.filter((p) => !p.archived && !isRemoteProject(p)).map((p) => distroIn(placeOf(p))))];
    },
    async distroOf(folder) {
      const reply = await source.command({ type: 'folder_place', folder }, 'folder_place').catch(() => null);
      return reply?.place ? distroIn(reply.place as Place) : null;
    },
    onProjectsMayChange(fn) {
      // A fresh install reads the agents' history (WSL included) after it starts; new history
      // arrives as `messages`.
      return source.onDataChanged?.((change) => {
        if (change.topics.some((t) => t === '*' || t === 'messages' || t === 'projects' || t === 'chats')) fn();
      }) ?? (() => undefined);
    },
    async terminalAgents(distro) {
      const reply = await source.command({ type: 'generic_clis', ...(distro ? { origin: `wsl:${distro}` } : {}) }, 'generic_clis', 8000);
      const raw = Array.isArray(reply.clis) ? reply.clis : Array.isArray(reply.specs) ? reply.specs : [];
      return (raw as { id?: string; name?: string; label?: string; binary?: string; installed?: boolean }[])
        .filter((c) => typeof c.binary === 'string' && c.binary)
        .map((c) => ({ id: c.id || c.binary!, name: c.name || c.label || c.binary!, binary: c.binary!, installed: Boolean(c.installed) }));
    },
    async load() {
      const legacy = legacyFlag();
      try {
        const reply = await api.get<{ state?: unknown; noyce_used?: boolean; carried_over?: boolean; agent_usable?: boolean | null }>('onboarding/state');
        const known = typeof reply.noyce_used === 'boolean';
        const usable = typeof reply.agent_usable === 'boolean' ? reply.agent_usable : null;
        // The desktop's saved state is the record; this browser's copy is only for when it does not answer.
        return { state: parseState(reply.state), noyceUsed: known ? Boolean(reply.noyce_used || reply.carried_over) : null, legacy, usable };
      } catch {
        // An older desktop without saved setup: keep what this browser saved, and never force setup.
        return { state: localCopy(), noyceUsed: null, legacy, usable: null };
      }
    },
    async save(state) {
      try { localStorage.setItem(LOCAL_KEY, JSON.stringify(state)); } catch { /* storage unavailable */ }
      await api.put('onboarding/state', state);
    },
    phone: readPhone,
    async enablePhoneAccess() {
      await api.post('remote/devices', { type: 'enable_account_access', remote_access_confirmed: true });
      return readPhone();
    },
    async showChats(all) {
      await api.post('remote/toggle', { share_all: all });
      return readPhone();
    },
    async notifications() {
      return (await readNotify()).approval_waiting === true;
    },
    async enableNotifications() {
      const current = await readNotify();
      const reply = await source.command({ type: 'notification_settings', settings: { ...current, approval_waiting: true, needs_attention: true } }, 'notification_settings', 8000);
      // Read back what the desktop saved rather than trusting the request.
      return ((reply.settings as Record<string, unknown>) || {}).approval_waiting === true;
    },
    async trustChosen() {
      const reply = await source.command({ type: 'project_trust' }, 'project_trust', 8000);
      return Array.isArray(reply.projects) && reply.projects.length > 0;
    },
  };
}

export const DEMO_SETUP_NOTE = 'This is the demo: the results are samples and nothing on your computer is checked or changed.';

const step = (id: string, label: string, state: string, note: string, command?: string, optional = false) => ({ id, label, state, note, optional, command: command ?? null });

/** Sample results for the website demo (`/demo?setup=1`). Nothing here runs a check. */
export function demoBackend(source?: Source, options: { wsl?: boolean } = {}): OnboardingBackend {
  let state: OnboardingState | null = null;
  const distro = 'Ubuntu-22.04';
  const refuse = () => Promise.reject(new Error('The demo cannot change settings. Install Noyce to set this up on your computer.'));
  return {
    demo: true,
    async status(where) {
      // `?setup=wsl`: projects live in WSL, where only Claude Code is installed.
      if (where) {
        return [
          { provider: 'claude', name: 'Claude Code', distro: where, ready: true, account: 'ayesha@example.com', version: '2.4.1 (Claude Code)', steps: [
            step('installed', 'Installed', 'done', '2.4.1 (Claude Code)'),
            step('signed_in', 'Signed in', 'done', 'Signed in as ayesha@example.com'),
            step('integrated', 'Noyce hook', 'done', 'Added'),
          ] },
          { provider: 'codex', name: 'Codex', distro: where, ready: false, steps: [
            step('installed', 'Installed', 'todo', `Not installed in WSL: ${where}`, 'npm install -g @openai/codex'),
            step('signed_in', 'Signed in', 'todo', 'No sign-in recorded', 'codex login'),
          ] },
          { provider: 'antigravity', name: 'Antigravity', distro: where, ready: false, steps: [
            step('installed', 'Installed', 'todo', `Not installed in WSL: ${where}`, 'curl -fsSL https://antigravity.google/cli/install.sh | bash'),
            step('signed_in', 'Signed in', 'todo', 'Antigravity has not run here yet', 'agy  (then finish sign-in in the browser)'),
          ] },
          { provider: 'opencode', name: 'OpenCode', distro: where, ready: false, steps: [
            step('installed', 'Installed', 'todo', `Not installed in WSL: ${where}`, 'curl -fsSL https://opencode.ai/install | bash'),
            step('signed_in', 'Signed in', 'unknown', 'Noyce cannot check OpenCode sign-in. If OpenCode asks you to connect a provider, run this command.', 'opencode auth login'),
          ] },
        ];
      }
      return [
        { provider: 'claude', name: 'Claude Code', ready: false, account: 'ayesha@example.com', version: '2.4.1 (Claude Code)', steps: [
          step('installed', 'Installed', 'done', '2.4.1 (Claude Code)'),
          step('signed_in', 'Signed in', 'done', 'Signed in as ayesha@example.com'),
          step('integrated', 'Noyce hook', 'todo', 'Lets Noyce show Claude Code limits and send its approval requests to your phone. Your settings file is backed up first.', 'noyce integrate claude'),
        ] },
        { provider: 'codex', name: 'Codex', ready: false, version: 'codex-cli 0.162.0', steps: [
          step('installed', 'Installed', 'done', 'codex-cli 0.162.0'),
          step('signed_in', 'Signed in', 'todo', 'No sign-in recorded', 'codex login'),
        ] },
        { provider: 'antigravity', name: 'Antigravity', ready: false, steps: [
          step('installed', 'Installed', 'todo', 'Not found on PATH', 'curl -fsSL https://antigravity.google/cli/install.sh | bash'),
          step('signed_in', 'Signed in', 'todo', 'Antigravity has not run here yet', 'agy  (then finish sign-in in the browser)'),
        ] },
        { provider: 'opencode', name: 'OpenCode', ready: false, version: '0.15.2', steps: [
          step('installed', 'Installed', 'done', '0.15.2'),
          step('signed_in', 'Signed in', 'unknown', 'Noyce cannot check OpenCode sign-in. If OpenCode asks you to connect a provider, run this command.', 'opencode auth login'),
        ] },
      ];
    },
    async terminalAgents() {
      return [{ id: 'aider', name: 'Aider', binary: 'aider', installed: true }, { id: 'goose', name: 'Goose', binary: 'goose', installed: false }];
    },
    async projectPlaces() {
      return options.wsl ? [distro, null] : [null];
    },
    async distroOf() {
      return null;
    },
    onProjectsMayChange() {
      return () => undefined;
    },
    async load() {
      return { state, noyceUsed: false, legacy: false, usable: null };
    },
    async save(next) {
      state = next;
    },
    async phone() {
      return { signedIn: false, email: null, access: false, devices: 0, shareAll: null };
    },
    enablePhoneAccess: refuse,
    showChats: refuse,
    async notifications() {
      return true;
    },
    enableNotifications: refuse,
    async trustChosen() {
      // The demo keeps its own sample trust levels; read them like the desktop's.
      if (!source) return false;
      const reply = await source.command({ type: 'project_trust' }, 'project_trust', 8000);
      return Array.isArray(reply.projects) && reply.projects.length > 0;
    },
  };
}
