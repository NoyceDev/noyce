// One reading of the link to the desktop for everything that shows it: the header dot, the
// computer sheet and the banner all start from the same state, so they cannot disagree.

export type LinkTone = 'online' | 'pending' | 'offline';

/** Green only while the link is ready; amber while it is being made; grey when it is down. */
export function linkTone(link: string): LinkTone {
  if (link === 'ready') return 'online';
  if (link === 'finding' || link === 'approving' || link === 'connecting') return 'pending';
  return 'offline';
}

/** The word for the dot, matching the banner under the header. */
export function linkWord(link: string): string {
  switch (linkTone(link)) {
    case 'online': return 'Connected';
    case 'pending': return link === 'approving' ? 'Waiting for approval' : 'Connecting';
    default: return 'Offline';
  }
}

/** One stepped banner while connecting; offline copy only after a real failure. */
export function linkBannerText(link: string, desktopName = '', step: 1 | 2 | 3 = 1, reason = ''): string {
  const target = desktopName.trim() || 'your desktop';
  switch (link) {
    case 'finding':
      return `Connecting to ${target}: step 1 of 3`;
    case 'connecting':
      return `Connecting to ${target}: step ${step === 3 ? 3 : 2} of 3`;
    case 'approving':
      return `Waiting for ${target} to accept this device. Keep Noyce open on it.`;
    case 'offline':
      return reason ? `Showing the last numbers it shared. ${reason}` : 'Your desktop is offline. Showing the last numbers it shared.';
    case 'no-desktop':
      return 'No desktop is shared with this account yet. On your desktop, open Settings, Devices and phone.';
    default:
      return '';
  }
}
