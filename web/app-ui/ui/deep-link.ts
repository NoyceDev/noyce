// Links that open the app somewhere other than a chat list: the tray, notifications, the old
// console and a typed `#/settings` all land in the right place on load.

export interface LegacyLink { route?: string; settings?: boolean; folder?: string }

/** Reads a location hash (with or without the leading #). Anything not recognised returns {}. */
export function legacyLink(hash: string): LegacyLink {
  const raw = hash.replace(/^#/, '');
  if (raw.startsWith('/')) {
    // The settings page is an overlay, not a route: `#/settings` and `#/settings/<page>` open it over Home.
    const [first] = raw.slice(1).split(/[/?]/);
    return first === 'settings' ? { route: '#/home', settings: true } : {};
  }
  const [name, query] = raw.split('?');
  if (name === 'usage' || name === 'limits' || name === 'projects') return { route: '#/insights' };
  if (name === 'settings' || name.startsWith('settings-') || name === 'auth') return { route: '#/home', settings: true };
  if (name === 'sessions' || name === 'chat' || name === 'overview') {
    const folder = new URLSearchParams(query || '').get('folder') || undefined;
    return { route: '#/home', folder };
  }
  return {};
}
