// Keeping an open chat current without fetching its whole page again, and matching what you just
// sent to the copy the agent saves. Both work from message ids and roles only, so they hold for
// every agent's transcript format.
import { isSentMessage } from '../ui/side-chat';
import type { Message } from './source';

/** How many of the newest events an open chat fetches when it hears of news. */
export const CHAT_TAIL = 12;

/**
 * Joins a freshly fetched end of the chat onto what is shown. Null when the two do not overlap
 * (more is new than the end holds): then the full page must be loaded instead.
 */
export function mergeTail(shown: Message[], tail: Message[], asked = CHAT_TAIL): Message[] | null {
  // Fewer than asked for: that is the whole chat.
  if (tail.length < asked) return tail;
  const at = shown.findIndex((m) => m.id === tail[0].id);
  if (at < 0) return null;
  return [...shown.slice(0, at), ...tail];
}

/** What a pending message knew when it was sent. */
export interface PendingMark {
  /** Id of the newest message shown when it was sent (null in an empty chat). */
  last: string | null;
  /** How many of your messages were still pending ahead of it. */
  ahead: number;
}

/**
 * Whether the agent has saved a message you sent. The words match; or, since some agents store
 * your words changed (attachments rewritten, a wrapper added), enough new user messages have
 * appeared since it was sent to account for it and every pending one ahead of it.
 */
export function pendingArrived(saved: Message[], pending: Message, mark?: PendingMark): boolean {
  const sentAt = Date.parse(pending.at);
  if (saved.some((m) => m.role === 'user' && isSentMessage(m.text, pending.text) && Date.parse(m.at) >= sentAt - 120000)) return true;
  if (!mark) return false;
  // Only messages after the one that was newest at the send count: older history loaded later
  // by scrolling up is not new.
  const from = mark.last === null ? 0 : saved.findIndex((m) => m.id === mark.last) + 1;
  if (from === 0 && mark.last !== null) return false;
  const fresh = saved.slice(from).filter((m) => m.role === 'user').length;
  return fresh > mark.ahead;
}
