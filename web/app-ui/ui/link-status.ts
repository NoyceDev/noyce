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
export function linkWord(link: string, remoteOff = false): string {
  switch (linkTone(link)) {
    case 'online': return 'Connected';
    case 'pending': return link === 'approving' ? 'Waiting for approval' : 'Connecting';
    default: return link === 'offline' && remoteOff ? 'Offline (Remote Off)' : 'Offline';
  }
}

/** Formats a host availability badge distinguishing unreachable hosts from Remote-OFF desktops. */
export function hostOfflineStatus(hostName: string, remoteEnabled?: boolean): string {
  const host = hostName.trim() || 'Desktop';
  return remoteEnabled === false ? `${host} Offline (Remote Off)` : `${host} Offline`;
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
      if (reason === 'remote_off') return `${desktopName.trim() || 'Desktop'} Offline (Remote Off)`;
      return reason ? `Showing the last numbers it shared. ${reason}` : 'Your desktop is offline. Showing the last numbers it shared.';
    case 'no-desktop':
      return 'No desktop is shared with this account yet. On your desktop, open Settings, Devices and phone.';
    default:
      return '';
  }
}

/** Read-only banner copy for a cached chat while the link is connecting or offline. */
export function cachedChatBanner(link: string, offlineStamp = ''): { badge: string; text: string; placeholder: string } {
  const age = offlineStamp ? `, as of ${offlineStamp === 'now' ? 'just now' : offlineStamp}` : '';
  if (link === 'offline') {
    return {
      badge: `Offline${age}`,
      text: 'Read-only while your desktop is off.',
      placeholder: 'Offline, read-only while your desktop is off',
    };
  }
  return {
    badge: `Saved copy${age}`,
    text: 'Saved copy. Connecting...',
    placeholder: 'Saved copy. Connecting...',
  };
}

/**
 * What an empty chat list says. Over Remote only shared chats are listed and sharing starts off,
 * so a computer with chats can list none here: say so, and how to share one.
 */
export function emptyChatListText(unshared: number, failed = false): string {
  if (failed) return 'Could not load the chat list from your computer. It did not answer in time.';
  if (unshared > 0) {
    const count = unshared === 1 ? '1 chat on your computer is' : `${unshared} chats on your computer are`;
    return `No chats are shared with Remote yet. ${count} not shared. To open one here, open its menu in Noyce on the computer and choose Share with Remote.`;
  }
  return 'No chats yet. Start one with New chat.';
}
