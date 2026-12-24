// What Settings > About says about updates. Pure, so each case can be tested without a desktop.
// It never says "latest version" unless the desktop has checked and found nothing newer.

export type UpdateStatus = {
  state: string;
  current_version: string;
  available_version: string | null;
  auto_update_enabled: boolean;
  last_checked_at?: string | null;
  last_error?: string | null;
  /** `in_app` (the desktop app), `cli` (the command on its own), `download`, or the package manager: `npm`, `homebrew`, `aur`. */
  method?: string;
  /** What the person has to do so that this copy can update. */
  needs?: 'password' | 'move' | 'access' | null;
  /** The version that ran before this one, which this copy can go back to. */
  back_to?: string | null;
  /** The available version is not installed by itself: it did not work here, or the person went back from it. */
  held?: { version: string; failed: string | null } | null;
  /** Noyce can run `update_command` itself. */
  can_run?: boolean;
  update_url?: string | null;
  update_command?: string | null;
};

export type UpdateAction =
  | { kind: 'restart'; label: string }
  | { kind: 'install'; label: string }
  | { kind: 'link'; href: string }
  | { kind: 'command'; command: string; run: boolean }
  | { kind: 'check' };

export const DOWNLOADS_PAGE = 'https://noyce.dev/downloads';
export const NPM_UPDATE = 'npm install -g @noycedev/cli@latest';

/** Package managers whose copies update with a command (`update_command` from the daemon). */
const MANAGERS: Record<string, string> = { npm: 'npm', homebrew: 'Homebrew', aur: 'your AUR helper' };

/** The staged version is older than the running one: the person chose to go back. */
function goesBack(u: UpdateStatus): boolean {
  const parts = (version: string) => version.split('.').map(Number);
  const [a, b] = [parts(u.available_version || ''), parts(u.current_version)];
  const at = a.findIndex((part, i) => part !== b[i]);
  return at >= 0 && a[at] < b[at];
}

const clock = (iso: string) => new Date(iso).toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' });

/** One line on where updates stand, plus the one action that moves them on. */
export function describeUpdate(u: UpdateStatus, canRestart: boolean): { text: string; error: boolean; action: UpdateAction } {
  const next = u.available_version;
  const method = u.method || 'in_app';
  if (u.state === 'ready' && next) {
    const link: UpdateAction = { kind: 'link', href: u.update_url || DOWNLOADS_PAGE };
    if (u.needs === 'access') return { text: `Noyce ${next} is out, but your account may not change the folder Noyce is in. Ask the person who installed it to install the new version. Your chats and settings stay.`, error: false, action: link };
    if (!canRestart && u.needs) return { text: `Noyce ${next} is ready. Open the Noyce app on this computer to install it.`, error: false, action: { kind: 'check' } };
    if (u.needs === 'move') return { text: `Noyce ${next} is ready, but Noyce cannot replace itself where it is now. Move it to your Applications folder first.`, error: false, action: { kind: 'restart', label: 'Move to Applications' } };
    if (canRestart && goesBack(u)) return { text: `Noyce ${next} is ready. Restart Noyce to go back to it. Your chats and settings stay.`, error: false, action: { kind: 'restart', label: 'Restart to go back' } };
    if (u.needs === 'password') return { text: `Noyce ${next} is ready. Your system asks for your password when you install it; Noyce then opens again.`, error: false, action: { kind: 'restart', label: 'Install update' } };
    return canRestart
      ? { text: `Noyce ${next} is ready. Restart Noyce to install it. If it does not start, Noyce puts this version back.`, error: false, action: { kind: 'restart', label: 'Restart to update' } }
      : { text: `Noyce ${next} is ready. It installs the next time you quit Noyce on this computer.`, error: false, action: { kind: 'check' } };
  }
  if (u.state === 'downloading' && next) {
    return { text: `Noyce ${next} is available. Downloading it in the background; you can keep working.`, error: false, action: { kind: 'check' } };
  }
  if (u.state === 'available' && next) {
    if (u.held) {
      const install: UpdateAction = { kind: 'install', label: `Install ${next}` };
      return u.held.failed
        ? { text: `Noyce ${next} was not installed: ${u.held.failed}. You are on ${u.current_version}, and nothing was lost. Noyce waits for the next version unless you try this one again.`, error: false, action: install }
        : { text: `You went back from Noyce ${next}. Noyce waits for the next version unless you install this one again.`, error: false, action: install };
    }
    if (method === 'cli') return { text: `Noyce ${next} is available. Run this command in a terminal, then restart Noyce:`, error: false, action: { kind: 'command', command: u.update_command || 'noyce update', run: false } };
    if (MANAGERS[method]) {
      const command = u.update_command || (method === 'npm' ? NPM_UPDATE : '');
      if (command) return { text: u.can_run ? `Noyce ${next} is available. Update now, or run this command in a terminal:` : `Noyce ${next} is available. Close Noyce, run this command in a terminal, then start Noyce again:`, error: false, action: { kind: 'command', command, run: Boolean(u.can_run) } };
    }
    if (method === 'download') {
      return { text: `Noyce ${next} is available. Noyce cannot install updates on this system by itself: download the new version and install it over this one. Your chats and settings stay.`, error: false, action: { kind: 'link', href: u.update_url || DOWNLOADS_PAGE } };
    }
    return { text: `Noyce ${next} is available. Turn on Update automatically to download it in the background.`, error: false, action: { kind: 'check' } };
  }
  if (u.state === 'error') {
    const why = (u.last_error || 'the update server did not answer').replace(/\.$/, '');
    return { text: `Could not check for updates: ${why}. Check your internet connection, then select Check now again.`, error: true, action: { kind: 'check' } };
  }
  if (u.state === 'up_to_date' && u.last_checked_at) {
    return { text: `You have the latest version. Checked at ${clock(u.last_checked_at)}.`, error: false, action: { kind: 'check' } };
  }
  if (u.state === 'disabled') {
    return { text: 'Automatic update checks are off. Select Check now to look for a new version.', error: false, action: { kind: 'check' } };
  }
  return { text: 'Not checked yet. Select Check now to look for a new version.', error: false, action: { kind: 'check' } };
}

/** Title and description for the automatic-updates switch, which differ by how this copy updates. */
export function autoUpdateCopy(method: string | undefined): { title: string; desc: string } {
  if (method && MANAGERS[method]) return { title: 'Check for updates automatically', desc: `Checks every 6 hours and tells you when a new version is out. You update it with ${MANAGERS[method]}.` };
  if (method === 'cli') return { title: 'Check for updates automatically', desc: 'Checks every 6 hours and tells you when a new version is out. You install it with noyce update.' };
  if (method === 'download') return { title: 'Check for updates automatically', desc: 'Checks every 6 hours and tells you when a new version is out, with a link to download it.' };
  return { title: 'Update automatically', desc: 'Checks every 6 hours and downloads new versions in the background. They install when you restart Noyce.' };
}
