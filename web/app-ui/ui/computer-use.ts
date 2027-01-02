// Computer use: the shapes the desktop answers with, and the plain words for them.

export type DesktopGrant = {
  app: string;
  grantee: 'agents' | 'jake';
  level: 'view' | 'click' | 'full';
  scope: { kind: 'once' | 'minutes' | 'always'; expires_at?: string };
  granted_at: string;
};

export type DesktopRoutine = { name: string; app: string; params: string[]; steps: number; created_at: string };

export type DesktopAccess = {
  grants: DesktopGrant[];
  sensitive: string[];
  show_pointer: boolean;
  /** Agents use every app without asking for each. A computer from before this setting leaves it out. */
  allow_all?: boolean;
  /** No question before a step that cannot be undone. */
  skip_step_questions?: boolean;
  routines: DesktopRoutine[];
  /** False: this computer has no screen Noyce can use. */
  available: boolean;
  /** Why it has none, when the computer says. */
  unavailable_reason?: string | null;
  /** A permission of that computer's system that computer use still lacks, and where to give it, in its own words. The switch still works: turning it on asks for the permission. */
  permission_needed?: string | null;
  /** When the keyboard and mouse are not held back on that computer although an agent works, in its own words. */
  hold_limit?: string | null;
};

export type DesktopStatus = { active: boolean; locked: boolean; chat: string; agent: string; app: string; step: string };

/**
 * The two settings that ask less. Each is off until the person reads what it gives up and agrees;
 * turning one off needs no question. `stays` is what the setting does not change.
 */
export const ASK_LESS = [
  {
    key: 'allow_all', set: 'desktop_allow_all_set',
    title: 'Use every app without asking',
    desc: 'Agents in your chats use any app, and open apps, without asking for each one. Terminals too, where an agent can run any command.',
    ask: 'Use every app without asking?',
    gives: 'Agents in your chats will look at, click and type in any app, and open apps, without asking for each one. This includes terminals, where an agent can run any command, outside the limits its own permissions set.',
    stays: 'Password managers, banking apps and apps you marked look-only stay look-only. Noyce itself and windows that run as administrator are never used. Steps that cannot be undone are still asked about, unless you turn that off too. Jake is not covered: he keeps to the apps you gave him.',
    action: 'Use every app without asking',
  },
  {
    key: 'skip_step_questions', set: 'desktop_step_questions_set',
    title: 'Do not ask before steps that cannot be undone',
    desc: 'Steps such as Send, Delete and Pay run without a question.',
    ask: 'Stop asking before steps that cannot be undone?',
    gives: 'Agents in your chats will send, delete and pay without a question, and delete past the bin. Nothing can take these steps back.',
    stays: 'Jake is not covered: he still asks.',
    action: 'Stop asking',
  },
] as const;

const LEVELS = { view: 'Look', click: 'Look and click', full: 'Look, click and type' };

/** One permission in words: what is allowed, who may, and for how long (local time). */
export function grantText(grant: DesktopGrant): string {
  const { kind, expires_at: until } = grant.scope;
  const long = kind === 'always' ? 'Always'
    : kind === 'minutes' && until ? `Until ${new Date(until).toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' })}`
      : kind === 'once' ? 'Once' : 'For a short time';
  return `${LEVELS[grant.level] ?? grant.level} · ${grant.grantee === 'jake' ? 'Jake' : 'Agents'} · ${long}`;
}

const APP_NAMES: Record<string, string> = { windows: 'outlook.exe', macos: 'com.apple.mail', linux: 'thunderbird' };

/** An example of how this computer names a program; all three when its system is not known. */
export function appNameHint(platform?: string): string {
  return APP_NAMES[platform ?? ''] ?? 'outlook.exe, com.apple.mail or thunderbird';
}

export function unavailableText(why: string | null | undefined): string {
  return why ? `Not available here: ${why}` : 'Not available on this computer.';
}

/** Permissions by app: Remove takes all of an app's permissions, so an app has one row. */
export function grantsByApp(grants: DesktopGrant[]): [string, DesktopGrant[]][] {
  const apps = new Map<string, DesktopGrant[]>();
  for (const grant of grants) apps.set(grant.app, [...(apps.get(grant.app) ?? []), grant]);
  return [...apps];
}
