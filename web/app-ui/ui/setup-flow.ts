// First-run setup: three short steps (agents, first project, phone and notifications), each
// skippable, with progress kept by the desktop so it resumes. Pure, so the decisions (when setup
// opens, what counts as ready, what the Home checklist still lists) can be tested without a desktop.
// Every "done" here comes from a live check the desktop ran; nothing is assumed.

import type { SetupStep } from './setup-steps';

export type StepId = 'agents' | 'project' | 'phone';

export const STEPS: { id: StepId; label: string }[] = [
  { id: 'agents', label: 'Your agents' },
  { id: 'project', label: 'Your first project' },
  { id: 'phone', label: 'Phone and notifications' },
];

/** Agents with their own live checks, in the order they are shown. */
export const PROVIDER_KEYS = ['claude', 'codex', 'antigravity', 'opencode'] as const;

export interface OnboardingState {
  version: 1;
  step: StepId;
  /** Agent keys: a provider (`claude`, `codex`, `antigravity`, `opencode`) or `cli:<binary>`. */
  selected: string[];
  /** True once the person changed the selection, so detection never overrides their choice. */
  picked: boolean;
  project: { folder: string; name: string } | null;
  skipped: StepId[];
  /** Reached the end. */
  finished: boolean;
  /** Closed before the end: setup does not open by itself again. */
  closed: boolean;
  /** The Home checklist is folded into one line (it stays until everything is done or set aside). */
  checklistCollapsed: boolean;
  /** Checklist items set aside with Not now. */
  dismissed: string[];
  /** When setup last opened by itself because no agent was installed (ms since 1970). */
  nudgedAt: number | null;
}

export function freshState(): OnboardingState {
  return { version: 1, step: 'agents', selected: [], picked: false, project: null, skipped: [], finished: false, closed: false, checklistCollapsed: false, dismissed: [], nudgedAt: null };
}

const STEP_IDS = STEPS.map((s) => s.id);
const isStep = (v: unknown): v is StepId => typeof v === 'string' && (STEP_IDS as string[]).includes(v);
const isAgentKey = (v: unknown): v is string => typeof v === 'string' && ((PROVIDER_KEYS as readonly string[]).includes(v) || /^cli:[A-Za-z0-9._-]+$/.test(v));

/** Reads saved progress; anything unexpected is dropped rather than trusted. */
export function parseState(raw: unknown): OnboardingState | null {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return null;
  const r = raw as Record<string, unknown>;
  if (r.version !== 1) return null;
  const project = r.project && typeof r.project === 'object' ? r.project as Record<string, unknown> : null;
  return {
    version: 1,
    step: isStep(r.step) ? r.step : 'agents',
    selected: Array.isArray(r.selected) ? [...new Set(r.selected.filter(isAgentKey))] : [],
    picked: r.picked === true,
    project: project && typeof project.folder === 'string' && project.folder
      ? { folder: project.folder, name: typeof project.name === 'string' && project.name ? project.name : folderLabel(project.folder) }
      : null,
    skipped: Array.isArray(r.skipped) ? [...new Set(r.skipped.filter(isStep))] : [],
    finished: r.finished === true,
    closed: r.closed === true,
    // Older builds hid the list for good; it now folds into one line instead.
    checklistCollapsed: r.checklistCollapsed === true || r.checklistHidden === true,
    dismissed: Array.isArray(r.dismissed) ? [...new Set(r.dismissed.filter((d): d is string => typeof d === 'string' && d.length < 80))] : [],
    nudgedAt: typeof r.nudgedAt === 'number' && Number.isFinite(r.nudgedAt) ? r.nudgedAt : null,
  };
}

export function folderLabel(folder: string): string {
  return folder.split(/[\\/]/).filter(Boolean).pop() || folder;
}

/** Older builds kept setup progress in the browser (carried over from gnomcode-* keys). */
export const LEGACY_KEYS = ['noyce-onboarding-v2', 'noyce-onboarding-v1', 'gnomcode-onboarding-v2', 'gnomcode-onboarding-v1'];

export type GateMode = 'new' | 'returning' | 'existing' | 'unknown';

/**
 * Whether setup opens by itself on this launch, and which kind of Home checklist applies.
 * - Saved and unfinished: resume it (unless it was closed).
 * - Never saved, but Noyce was used here before (a chat started from Noyce, a saved project,
 *   carried-over data, or an older build ran setup): an existing install. Setup does not
 *   open for that; Home lists only what is actually missing.
 * - Never saved and Noyce never used: a fresh install, so setup opens. History in the agents' own
 *   logs does not count as using Noyce.
 * - The desktop did not answer: never force setup on someone who may have data.
 * Whatever came before, setup opens while it was never saved and the desktop says no agent can
 * start a chat (`usable` false). Setup the person closed or finished stays shut on launch;
 * `noAgentsNudge` reopens it at most once a day while no agent can start a chat.
 */
export function decideGate(input: { saved: OnboardingState | null; noyceUsed: boolean | null; legacy: boolean; usable?: boolean | null }): { open: boolean; mode: GateMode } {
  const { saved, noyceUsed, legacy } = input;
  if (input.usable === false && !saved) return { open: true, mode: 'new' };
  if (saved) return { open: !saved.finished && !saved.closed, mode: 'returning' };
  if (legacy || noyceUsed === true) return { open: false, mode: 'existing' };
  if (noyceUsed === false) return { open: true, mode: 'new' };
  return { open: false, mode: 'unknown' };
}

/** Setup opens by itself at most this often while no agent is installed. */
export const NUDGE_EVERY_MS = 24 * 60 * 60 * 1000;

/**
 * True when setup should open on the agents step because the desktop says no agent can start a
 * chat anywhere chats run (`agent_usable` false: installed and signed in counts, on this computer,
 * in the WSL distros that hold projects and on SSH machines). Unknown never opens it. At most once a day.
 */
export function noAgentsNudge(input: { usable: boolean | null; nudgedAt: number | null; now: number }): boolean {
  const { usable, nudgedAt, now } = input;
  return usable === false && (nudgedAt === null || now - nudgedAt >= NUDGE_EVERY_MS);
}

/** The WSL distro a folder lives in (`\\wsl.localhost\<distro>\...` or `\\wsl$\...`), or null for this computer. */
export function distroOf(folder: string | null | undefined): string | null {
  const m = /^[\\/]{2}wsl(?:\.localhost|\$)[\\/]([^\\/]+)/i.exec(folder || '');
  return m ? m[1] : null;
}

/** Distros that hold the given project folders, most recent first, each once. */
export function projectDistros(folders: string[]): string[] {
  return [...new Set(folders.map(distroOf).filter((d): d is string => Boolean(d)))];
}

/** Where projects live, most recent first, each once: a distro name, or null for this computer. */
export function projectPlaces(folders: string[]): (string | null)[] {
  return [...new Set(folders.map(distroOf))];
}

/** Where agents are checked, in words. */
export function locationLabel(distro: string | null): string {
  return distro ? `WSL: ${distro}` : 'This computer';
}

export type ProviderStatus = { provider: string; name: string; ready: boolean; distro?: string | null; account?: string | null; version?: string | null; steps: SetupStep[] };
export type TerminalAgent = { id: string; name: string; binary: string; installed: boolean };

/** The steps setup shows: what it takes to start a chat. Optional extras stay in Settings. */
export const SETUP_STEP_IDS = ['installed', 'signed_in', 'integrated'];

export function setupSteps(p: ProviderStatus): SetupStep[] {
  return p.steps.filter((s) => SETUP_STEP_IDS.includes(s.id));
}

/**
 * Words for a step that cannot count before the agent is installed (signing in to an agent that is
 * not there cannot work, and a sign-in left by an earlier install is not proof), or null when the
 * step stands on its own.
 */
export function afterInstallNote(p: ProviderStatus, step: SetupStep): string | null {
  if (step.id === 'installed') return null;
  const installed = p.steps.find((s) => s.id === 'installed');
  if (!installed || installed.state !== 'todo') return null;
  return step.id === 'signed_in' ? `Install ${p.name} first, then sign in.` : `Install ${p.name} first.`;
}

export type Verdict = {
  /** One short phrase for the agent's row. */
  label: string;
  tone: 'ok' | 'warn' | 'unknown';
  /** Installed and not known to be signed out: a chat can start. */
  canStart: boolean;
  /** Steps still needed, from live checks. */
  missing: SetupStep[];
  /** Steps Noyce could not check. */
  unchecked: SetupStep[];
};

/** Reads one agent's live checks. Only `done` counts as done; `unknown` is said as such. */
export function verdict(p: ProviderStatus): Verdict {
  const steps = setupSteps(p);
  const missing = steps.filter((s) => !s.optional && (s.state === 'todo' || s.state === 'waiting'));
  const unchecked = steps.filter((s) => s.state === 'unknown');
  const installed = steps.find((s) => s.id === 'installed');
  const signedIn = steps.find((s) => s.id === 'signed_in');
  if (!installed || installed.state !== 'done') {
    const missingLabel = p.distro ? `Not installed in WSL: ${p.distro}` : 'Not installed';
    return { label: installed?.state === 'unknown' ? 'Could not check' : missingLabel, tone: installed?.state === 'unknown' ? 'unknown' : 'warn', canStart: false, missing, unchecked };
  }
  if (signedIn && signedIn.state !== 'done' && signedIn.state !== 'unknown') return { label: 'Sign-in needed', tone: 'warn', canStart: false, missing, unchecked };
  if (missing.length > 0) return { label: `Can chat, ${missing.length} ${missing.length === 1 ? 'step' : 'steps'} left`, tone: 'warn', canStart: true, missing, unchecked };
  if (unchecked.length > 0) return { label: 'Installed, sign-in not checked', tone: 'unknown', canStart: true, missing, unchecked };
  return { label: 'Ready', tone: 'ok', canStart: true, missing, unchecked };
}

/** A terminal agent is checked for its program only; Noyce cannot check its sign-in. */
export function terminalVerdict(t: TerminalAgent): Verdict {
  return t.installed
    ? { label: 'Installed, sign-in not checked', tone: 'unknown', canStart: true, missing: [], unchecked: [] }
    : { label: 'Not installed', tone: 'warn', canStart: false, missing: [], unchecked: [] };
}

/** Installed agents are pre-selected, until the person changes the selection themselves. */
export function detectedSelection(providers: ProviderStatus[], terminal: TerminalAgent[]): string[] {
  const installed = providers.filter((p) => p.steps.find((s) => s.id === 'installed')?.state === 'done').map((p) => p.provider);
  return [...PROVIDER_KEYS.filter((k) => installed.includes(k)), ...terminal.filter((t) => t.installed).map((t) => `cli:${t.binary}`)];
}

/** Terminal agents worth listing: installed ones that are not already first-class (OpenCode is). */
export function listedTerminalAgents(terminal: TerminalAgent[]): TerminalAgent[] {
  return terminal.filter((t) => t.installed && t.id !== 'opencode' && !(PROVIDER_KEYS as readonly string[]).includes(t.binary));
}

/** The id the message box uses for an agent key. */
export function composerAgent(key: string): string {
  if (key === 'claude') return 'claude-code';
  if (key.startsWith('cli:')) return `generic-cli:${key.slice(4)}`;
  return key;
}

/** The agent key for a chat's agent, for agents seen in an existing install's history. */
export function agentKeyOf(chatAgent: string): string | null {
  if (chatAgent === 'claude-code' || chatAgent === 'claude') return 'claude';
  if (chatAgent === 'agy') return 'antigravity';
  return (PROVIDER_KEYS as readonly string[]).includes(chatAgent) ? chatAgent : null;
}

/** The agent the first chat opens with: the first selected one that can start, in display order. */
export function firstChatAgent(selected: string[], verdicts: Record<string, Verdict>): string | null {
  const order = [...PROVIDER_KEYS.filter((k) => selected.includes(k)), ...selected.filter((k) => k.startsWith('cli:'))];
  return order.find((k) => verdicts[k]?.canStart) ?? null;
}

export type PhoneStatus = { signedIn: boolean; email: string | null; access: boolean; devices: number };

export function phoneDone(p: PhoneStatus | null): boolean {
  return Boolean(p && p.signedIn && p.access && p.devices > 0);
}

export type ChecklistItem = { id: string; title: string; detail: string; step: StepId };

/** Words for the first step an agent still needs, for the checklist. */
function missingDetail(step: SetupStep): string {
  if (step.id === 'installed') return 'Not installed yet.';
  if (step.id === 'signed_in') return 'Not signed in yet.';
  if (step.id === 'integrated') return 'The Noyce hook is not added yet.';
  return `${step.label} is not done yet.`;
}

/**
 * What Home still lists, from live checks only, so each item clears itself once it is done.
 * New and returning setups list skipped or unfinished steps; an existing install lists only
 * problems with agents it already uses.
 */
export function checklistItems(input: {
  mode: GateMode;
  state: OnboardingState | null;
  providers: ProviderStatus[] | null;
  /** Any project has a trust level saved. */
  trustChosen: boolean | null;
  /** Agents seen in this desktop's chats. */
  usedAgents: string[];
  notificationsOn: boolean | null;
  phone: PhoneStatus | null;
  /** The desktop's word on whether any agent can start a chat (null: could not tell). */
  usable?: boolean | null;
}): ChecklistItem[] {
  const { mode, state, providers } = input;
  if (mode === 'unknown') return [];
  const items: ChecklistItem[] = [];
  const byKey = new Map((providers || []).map((p) => [p.provider, p]));
  const wanted = mode === 'existing' ? input.usedAgents : (state?.selected || []).filter((k) => byKey.has(k));
  for (const key of PROVIDER_KEYS.filter((k) => wanted.includes(k))) {
    const p = byKey.get(key);
    if (!p) continue;
    const v = verdict(p);
    // An existing install only hears about agents it has used that are installed but blocked.
    if (mode === 'existing' && v.missing.some((s) => s.id === 'installed')) continue;
    if (v.missing.length > 0) items.push({ id: `agent:${key}`, title: p.name, detail: missingDetail(v.missing[0]), step: 'agents' });
  }
  const anyReady = (providers || []).some((p) => verdict(p).canStart);
  if ((input.usable === false && items.length === 0) || (mode !== 'existing' && providers && !anyReady && wanted.length === 0)) {
    items.push({ id: 'agents', title: 'Set up an agent', detail: 'Noyce needs one installed, signed-in agent to start a chat.', step: 'agents' });
  }
  if (mode === 'existing') return items.filter((item) => !(state?.dismissed || []).includes(item.id));
  if (input.trustChosen === false) {
    items.push({ id: 'project', title: 'Pick your first project', detail: 'Choose a folder and how much agents may do there.', step: 'project' });
  }
  if (input.notificationsOn === false) {
    items.push({ id: 'notifications', title: 'Turn on notifications', detail: 'Get an alert when an agent needs you.', step: 'phone' });
  }
  if (input.phone && !phoneDone(input.phone)) {
    items.push({ id: 'phone', title: 'Use Noyce on your phone', detail: 'Optional. Answer agents from your phone.', step: 'phone' });
  }
  const dismissed = new Set(state?.dismissed || []);
  return items.filter((item) => !dismissed.has(item.id));
}

/** The next step after `step`, or null at the end. */
export function nextStep(step: StepId): StepId | null {
  const i = STEP_IDS.indexOf(step);
  return i >= 0 && i < STEP_IDS.length - 1 ? STEP_IDS[i + 1] : null;
}

export function previousStep(step: StepId): StepId | null {
  const i = STEP_IDS.indexOf(step);
  return i > 0 ? STEP_IDS[i - 1] : null;
}
