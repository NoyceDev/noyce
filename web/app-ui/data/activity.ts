import type { Chat } from './source';

/**
 * How long a chat still counts as active after its last activity. Agents often pause while they
 * wait on an event, so a chat must not drop to idle at once. The daemon applies the same window
 * in `RECENT_ACTIVITY_GRACE_MS` (crates/core/src/presence.rs); keep the two equal.
 */
export const ACTIVE_WINDOW_MS = 15 * 60 * 1000;

/** The one definition of "active" (green dot, Add pane list): running, waiting, or active in the last 15 minutes. */
export function isActive(chat: Pick<Chat, 'state' | 'lastAt'>, now: number = Date.now()): boolean {
  if (chat.state === 'running' || chat.state === 'waiting') return true;
  const at = Date.parse(chat.lastAt);
  return Number.isFinite(at) && now - at <= ACTIVE_WINDOW_MS && at - now <= ACTIVE_WINDOW_MS;
}

/** Dot class for a chat row: waiting keeps its own colour, any other active chat is green. */
export function dotState(chat: Pick<Chat, 'state' | 'lastAt'>, now: number = Date.now()): 'waiting' | 'running' | 'none' {
  if (chat.state === 'waiting') return 'waiting';
  return isActive(chat, now) ? 'running' : 'none';
}
