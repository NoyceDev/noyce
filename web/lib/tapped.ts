/**
 * What the address in a notification opens: `/console#/chat/<chat>/<computer>`. `hash` is the way
 * there without the computer, which is only for getting there: a reload must not go back to it.
 */
export function tappedOn(url: string): { chat: string; desktop: string; hash: string } {
  const at = url.indexOf('#');
  const [view = '', id = '', desktop = ''] = at < 0 ? [] : url.slice(at + 1).replace(/^\//, '').split('/');
  let chat = '';
  try { chat = view === 'chat' ? decodeURIComponent(id) : ''; } catch { /* not an address of ours */ }
  return { chat, desktop: /^[0-9a-f]{32}$/.test(desktop) ? desktop : '', hash: `#/${view}${id && `/${id}`}` };
}

/** Whether what a notification opens is what the page shows: a chat by any of its ids, or Jake. */
export function showsNow(url: string, view: string, ids: (string | null | undefined)[]): boolean {
  const { chat, hash } = tappedOn(url);
  return chat ? view === 'chat' && ids.includes(chat) : view === 'jake' && hash === '#/jake';
}
