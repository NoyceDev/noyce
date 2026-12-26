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
  /** When it began to wait (ms), for one that waited in the queue: the agent may have had it since. */
  since?: number;
}

/**
 * Whether the agent has saved a message you sent. The words match a message saved since it was
 * sent; or, since some agents store your words changed (attachments rewritten, a wrapper added),
 * enough new user messages have appeared since it was sent to account for it and every pending one
 * ahead of it. A message sent before the chat loaded (or the initial launch prompt) has no mark:
 * then matching words saved within two minutes count, or any agent reply saved strictly after it
 * was sent proves the conversation has already moved past it.
 */
export function pendingArrived(saved: Message[], pending: Message, mark?: PendingMark): boolean {
  const sentAt = Date.parse(pending.at);
  const byWords = () => saved.some((m) => m.role === 'user' && isSentMessage(m.text, pending.text) && Date.parse(m.at) >= (mark?.since ?? sentAt) - 120000);
  if (!mark) {
    if (byWords()) return true;
    return saved.some((m) => m.role !== 'user' && m.role !== 'system' && Date.parse(m.at) > sentAt);
  }
  // Only messages after the one that was newest at the send count: an older message with the
  // same words (you sent "continue" before) is not this one, and history loaded later by
  // scrolling up is not new.
  const from = mark.last === null ? 0 : saved.findIndex((m) => m.id === mark.last) + 1;
  // The newest message at the send is no longer shown (the page was reloaded): fall back to words.
  if (from === 0 && mark.last !== null) return byWords();
  const fresh = saved.slice(from).filter((m) => m.role === 'user');
  return fresh.some((m) => isSentMessage(m.text, pending.text)) || fresh.length > mark.ahead;
}

/**
 * What a message knew that waited in the queue and has gone out now, or null when the agent's own
 * copy is shown already. That can be long ago: the phone was away when the message went out.
 */
export function takenFromQueue(saved: Message[], text: string, seen: { last: string | null; at: number }, ahead: number): PendingMark | null {
  const mark = { last: seen.last, ahead: 0, since: seen.at };
  const at = seen.last === null ? 0 : saved.findIndex((m) => m.id === seen.last) + 1;
  const yours = at === 0 && seen.last !== null ? [] : saved.slice(at).filter((m) => m.role === 'user');
  const known = at === 0 && seen.last !== null
    ? pendingArrived(saved, { id: '', role: 'user', text, tool: null, at: new Date(seen.at).toISOString() }, mark)
    : yours.some((m) => isSentMessage(m.text, text));
  return known ? null : { ...mark, ahead: yours.length + ahead };
}

/**
 * The queued messages the agent does not have yet. Its own copy can be in the chat a while before
 * the queue is read again, and the message would stand there twice. One copy answers for one message.
 */
export function notInChatYet<T extends { id: string; text: string }>(waiting: T[], saved: Message[], seen: Map<string, { last: string | null; at: number }>): T[] {
  const used = new Set<string>();
  return waiting.filter((q) => {
    const mark = seen.get(q.id);
    if (!mark) return true;
    const from = saved.findIndex((m) => m.id === mark.last) + 1;
    const copy = saved.slice(from).find((m) => m.role === 'user' && !used.has(m.id) && isSentMessage(m.text, q.text) && (from > 0 || Date.parse(m.at) >= mark.at));
    if (copy) used.add(copy.id);
    return !copy;
  });
}

/** How long a sent message may go unseen in the agent's history before the chat says so. */
export const UNSEEN_AFTER_MS = 120000;

/**
 * Checks whether an unconfirmed pending message has waited past `UNSEEN_AFTER_MS` while the agent
 * is not running, returning either the message to flag now or when to re-check it.
 */
export function unseenStatus(
  loaded: Message[] | null,
  pending: Message[],
  isArrived: (message: Message) => boolean,
  chatState: string,
  now = Date.now(),
): { unseen: Message | null; candidate: Message | null; dueMs: number | null } {
  if (loaded === null || chatState === 'running') return { unseen: null, candidate: null, dueMs: null };
  const oldest = pending.find((p) => !isArrived(p) && !p.text.startsWith('!'));
  if (!oldest) return { unseen: null, candidate: null, dueMs: null };
  const dueMs = Date.parse(oldest.at) + UNSEEN_AFTER_MS - now;
  if (!Number.isFinite(dueMs)) return { unseen: null, candidate: null, dueMs: null };
  return dueMs <= 0 ? { unseen: oldest, candidate: oldest, dueMs: 0 } : { unseen: null, candidate: oldest, dueMs };
}
