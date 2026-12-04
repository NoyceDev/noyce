import { isActive } from '../data/activity';
import type { Chat } from '../data/source';

/**
 * Chats the "Add pane" menu can offer. "Running" is the same signal as the green dot in the
 * sidebar (`isActive`: running, waiting, or active in the last 15 minutes); older idle chats are never listed.
 * `attachable` are hosted by Noyce (a live terminal exists); `outside` are running in another
 * app, which Noyce can watch but cannot attach a terminal to.
 */
export function addPaneChoices(chats: Chat[], currentId: string, now: number = Date.now()): { attachable: Chat[]; outside: Chat[] } {
  const running = chats
    .flatMap((item) => [item, ...item.subagents])
    .filter((item) => item.id !== currentId && isActive(item, now))
    .sort((a, b) => b.lastAt.localeCompare(a.lastAt));
  return {
    attachable: running.filter((item) => item.hostedId || item.managed === true),
    outside: running.filter((item) => !item.hostedId && item.managed === false),
  };
}

/**
 * Chats the "Add pane" menu offers to open as a chat pane: every chat but the current one,
 * active ones first, then the most recent. Chats in the current chat's project come first
 * (`here`); a few from other projects follow (`elsewhere`). Running subagents are included;
 * archived chats are not. Outside chats are listed too: their pane shows read-only.
 */
export function chatPaneChoices(chats: Chat[], current: Pick<Chat, 'id' | 'project'>, now: number = Date.now(), limit = { here: 8, elsewhere: 6 }): { here: Chat[]; elsewhere: Chat[] } {
  const all = chats
    .flatMap((item) => [item, ...item.subagents.filter((sub) => isActive(sub, now))])
    .filter((item) => item.id !== current.id && !item.archived);
  const active = (item: Chat) => (isActive(item, now) ? 1 : 0);
  all.sort((a, b) => active(b) - active(a) || b.lastAt.localeCompare(a.lastAt));
  return {
    here: all.filter((item) => item.project === current.project).slice(0, limit.here),
    elsewhere: all.filter((item) => item.project !== current.project).slice(0, limit.elsewhere),
  };
}
