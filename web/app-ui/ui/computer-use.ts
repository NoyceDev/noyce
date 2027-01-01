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
};

export type DesktopStatus = { active: boolean; locked: boolean; chat: string; agent: string; app: string; step: string };

const LEVELS = { view: 'Look', click: 'Look and click', full: 'Look, click and type' };

/** One permission in words: what is allowed, who may, and for how long (local time). */
export function grantText(grant: DesktopGrant): string {
  const { kind, expires_at: until } = grant.scope;
  const long = kind === 'always' ? 'Always'
    : kind === 'minutes' && until ? `Until ${new Date(until).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit', hourCycle: 'h23' })}`
      : kind === 'once' ? 'Once' : 'For a short time';
  return `${LEVELS[grant.level] ?? grant.level} · ${grant.grantee === 'jake' ? 'Jake' : 'Agents'} · ${long}`;
}

/** Permissions by app: Remove takes all of an app's permissions, so an app has one row. */
export function grantsByApp(grants: DesktopGrant[]): [string, DesktopGrant[]][] {
  const apps = new Map<string, DesktopGrant[]>();
  for (const grant of grants) apps.set(grant.app, [...(apps.get(grant.app) ?? []), grant]);
  return [...apps];
}
