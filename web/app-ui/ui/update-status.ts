// What Settings > About says about updates. Pure, so each case can be tested without a desktop.
// It never says "latest version" unless the desktop has checked and found nothing newer.

export type UpdateStatus = {
  state: string;
  current_version: string;
  available_version: string | null;
  auto_update_enabled: boolean;
  last_checked_at?: string | null;
  last_error?: string | null;
  /** `in_app` (Windows desktop), `download` (macOS and Linux desktop, standalone CLI), or the package manager: `npm`, `homebrew`, `aur`. */
  method?: string;
  update_url?: string | null;
  update_command?: string | null;
};

export type UpdateAction =
  | { kind: 'restart' }
  | { kind: 'link'; href: string }
  | { kind: 'command'; command: string }
  | { kind: 'check' };

export const DOWNLOADS_PAGE = 'https://noyce.dev/downloads';
export const NPM_UPDATE = 'npm install -g @noycedev/cli@latest';

/** Package managers whose copies update with a command (`update_command` from the daemon). */
const MANAGERS: Record<string, string> = { npm: 'npm', homebrew: 'Homebrew', aur: 'your AUR helper' };

const clock = (iso: string) => new Date(iso).toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' });

/** One line on where updates stand, plus the one action that moves them on. */
export function describeUpdate(u: UpdateStatus, canRestart: boolean): { text: string; error: boolean; action: UpdateAction } {
  const next = u.available_version;
  const method = u.method || 'in_app';
  if (u.state === 'ready' && next) {
    return canRestart
      ? { text: `Noyce ${next} is ready. Restart Noyce to install it.`, error: false, action: { kind: 'restart' } }
      : { text: `Noyce ${next} is ready. It installs the next time you quit Noyce on this computer.`, error: false, action: { kind: 'check' } };
  }
  if (u.state === 'downloading' && next) {
    return { text: `Noyce ${next} is available. Downloading it in the background; you can keep working.`, error: false, action: { kind: 'check' } };
  }
  if (u.state === 'available' && next) {
    if (MANAGERS[method]) {
      const command = u.update_command || (method === 'npm' ? NPM_UPDATE : '');
      if (command) return { text: `Noyce ${next} is available. Run this command in a terminal to update, then restart Noyce:`, error: false, action: { kind: 'command', command } };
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
  if (method === 'download') return { title: 'Check for updates automatically', desc: 'Checks every 6 hours and tells you when a new version is out, with a link to download it.' };
  return { title: 'Update automatically', desc: 'Checks every 6 hours and downloads new versions in the background. They install when you restart Noyce.' };
}
