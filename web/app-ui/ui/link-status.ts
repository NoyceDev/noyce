// One reading of the link to the desktop for everything that shows it: the header dot, the
// computer sheet and the pill all start from the same state, so they cannot disagree.

export type LinkTone = 'online' | 'pending' | 'offline';

/** Green only while the link is ready; amber while it is being made; grey when it is down. */
export function linkTone(link: string): LinkTone {
  if (link === 'ready') return 'online';
  if (link === 'finding' || link === 'approving' || link === 'connecting') return 'pending';
  return 'offline';
}

/** The word for the dot, matching the pill under the header. */
export function linkWord(link: string, remoteOff = false): string {
  switch (linkTone(link)) {
    case 'online': return 'Connected';
    case 'pending': return link === 'approving' ? 'Waiting for approval' : 'Connecting';
    default: return link === 'offline' && remoteOff ? 'Offline (Remote Off)' : 'Offline';
  }
}

/** A host's availability under its name (which the row already shows): unreachable, or Remote off too. */
export function hostOfflineStatus(remoteEnabled?: boolean): string {
  return remoteEnabled === false ? 'Offline (Remote Off)' : 'Offline';
}

/** The word or two on the pill. */
export function linkPillWord(link: string): string {
  switch (link) {
    case 'approving': return 'Accept on your computer';
    case 'no-desktop': return 'No computer yet';
    case 'offline': return 'Offline';
    default: return 'Connecting';
  }
}

/** What the pill says when it is pressed. */
export function linkBannerText(link: string, desktopName = '', reason = ''): string {
  const target = desktopName.trim() || 'your desktop';
  switch (link) {
    case 'finding':
    case 'connecting':
      return `Connecting to ${target}.`;
    case 'approving':
      return reason || `Waiting for ${target} to accept this device. Keep Noyce open on it.`;
    case 'offline':
      if (reason === 'remote_off') return `${desktopName.trim() || 'Desktop'} Offline (Remote Off)`;
      return reason || 'Your desktop is offline.';
    case 'no-desktop':
      return 'No desktop is shared with this account yet. On your desktop, open Settings, Devices and phone.';
    default:
      return '';
  }
}

/**
 * What an empty chat list says. Over Remote only shared chats are listed and sharing starts off,
 * so a computer with chats can list none here: say so, and how to share one.
 */
export function emptyChatListText(unshared: number, failed = false): string {
  if (failed) return 'Could not load the chat list from your computer. It did not answer in time.';
  if (unshared > 0) {
    const count = unshared === 1 ? '1 chat on your computer is' : `${unshared} chats on your computer are`;
    return `No chats to show yet. ${count} not shown here. In Noyce on the computer, open one and turn on Show on phone in its Overview, or show all of them in Settings > Devices and phone.`;
  }
  return 'No chats yet. Start one with New chat.';
}
