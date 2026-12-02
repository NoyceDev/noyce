// Desktop account session state helpers. Never stores or exposes tokens.

export interface DesktopAccountSession {
  paired: boolean;
  email: string | null;
}

export interface DesktopAccountState {
  status: 'loading' | 'signed-in' | 'signed-out' | 'error';
  email: string | null;
  error: string;
}

/** Classifies `/api/v1/auth/session` into a displayable state without retaining any extra fields. */
export function desktopAccountState(
  session: { paired?: unknown; email?: unknown } | null | undefined,
  error?: string | null,
): DesktopAccountState {
  if (error) return { status: 'error', email: null, error };
  if (session == null) return { status: 'loading', email: null, error: '' };
  if (session.paired === true) {
    const email = typeof session.email === 'string' && session.email.trim() ? session.email.trim() : null;
    return { status: 'signed-in', email, error: '' };
  }
  return { status: 'signed-out', email: null, error: '' };
}

/** Whether the desktop console should show the signed-out status banner. */
export function shouldShowSignedOutBanner(sourceKind: string, state: DesktopAccountState): boolean {
  return sourceKind === 'local' && state.status === 'signed-out';
}

const listeners = new Set<() => void>();

/** Subscribes to in-app desktop sign-in / sign-out changes so banners update without a restart. */
export function onDesktopAccountChanged(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

/** Broadcasts that the desktop account session changed (after sign-in or sign-out). */
export function notifyDesktopAccountChanged(): void {
  for (const listener of [...listeners]) {
    listener();
  }
}
