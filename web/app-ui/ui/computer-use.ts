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
  routines: DesktopRoutine[];
  /** False: this computer has no screen Noyce can use. */
  available: boolean;
  /** Why it has none, when the computer says. */
  unavailable_reason?: string | null;
};

export type DesktopStatus = { active: boolean; locked: boolean; chat: string; agent: string; app: string; step: string };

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
