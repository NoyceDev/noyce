import { isActive } from '../data/activity';
import type { Chat } from '../data/source';

/**
 * Chats the "Add pane" menu can offer. "Running" is the same signal as the green dot in the
 * sidebar (`isActive`: running, waiting, or active in the last 15 minutes); older idle chats are never listed.
 * `attachable` are hosted by Gnomcode (a live terminal exists); `outside` are running in another
 * app, which Gnomcode can watch but cannot attach a terminal to.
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
