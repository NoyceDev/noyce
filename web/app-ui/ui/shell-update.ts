// The Android app's own updater, as the page sees it (mobile/www/shell-update.mjs).
export interface ShellUpdateStatus { state: 'idle' | 'checking' | 'downloading' | 'ready' | 'allow' | 'installing' | 'error'; current: string; next: string; error: string }
export interface ShellUpdate { readonly status: ShellUpdateStatus; check(options?: { manual?: boolean }): Promise<ShellUpdateStatus>; install(): Promise<ShellUpdateStatus>; allow(): Promise<ShellUpdateStatus> }

/** The Android app's updater; undefined in a browser and on a computer. */
export const shellUpdate = () => (window as unknown as { noyceShellUpdate?: ShellUpdate }).noyceShellUpdate;

/** What the phone says about its own update, and the one thing the person can press. */
export function describeShellUpdate(u: ShellUpdateStatus): { text: string; error: string; action: { label: string; run: 'install' | 'allow' | 'check' } | null } {
  const next = u.next ? `Noyce ${u.next}` : 'The new version';
  switch (u.state) {
    case 'checking': return { text: 'Checking for a new version...', error: '', action: null };
    case 'downloading': return { text: `${next} is downloading.`, error: '', action: null };
    case 'ready': return { text: `${next} is ready. Android may ask you to confirm; Noyce closes, and you open it again. Your chats stay on your computer.`, error: u.error, action: { label: 'Install', run: 'install' } };
    case 'allow': return { text: `Android asks once whether Noyce may install its own updates. Turn on "Allow from this source" on the next page, then come back.`, error: u.error, action: { label: 'Open the switch', run: 'allow' } };
    case 'installing': return { text: `Android is installing ${next}. Open Noyce again when it closes.`, error: '', action: null };
    case 'error': return { text: '', error: u.error, action: { label: 'Try again', run: 'check' } };
    default: return { text: u.current ? `You have Noyce ${u.current}.` : '', error: '', action: { label: 'Check now', run: 'check' } };
  }
}

export function runShellUpdate(run: 'install' | 'allow' | 'check'): void {
  const updater = shellUpdate();
  if (updater) void (run === 'check' ? updater.check({ manual: true }) : updater[run]());
}
