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
