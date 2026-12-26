import type { Message } from './source';

/** What the computer says about the message an agent is writing (`message_being_written`). */
export type Written = { hosted: boolean; at: number; /** Null: as before. */ text: string | null; stored?: boolean; /** The newest reply in the chat's history. */ last?: string | null };

/** A reply still being written, and the newest finished one it comes after. */
export type Growing = { text: string; last: string | null };

/** What to show after an answer: what is shown stays when it is stored or was given up. */
export const nextGrowing = (now: Growing | null, answer: Written, text: string): Growing | null =>
  (!answer.stored && text && !(now?.text === text && answer.text === null) ? { text, last: answer.last ?? null } : now);

/** Whether the finished message is in the chat: then it is shown instead, in the same drawing. */
export function isFinished(growing: Growing, messages: readonly Message[], screenText = false): boolean {
  const at = growing.last === null ? -1 : messages.findLastIndex((m) => m.id === growing.last);
  if (growing.last !== null && at < 0) return false;
  const after = messages.slice(at + 1);
  if (after.some((m) => m.role === 'assistant' && !m.thought)) return true;
  // Codex's terminal can redraw only a middle fragment of commentary after the log saved it.
  // Compare with the anchor only in the same turn. A common short phrase is not an identity.
  if (!screenText || at < 0 || after.some((m) => m.role === 'user')) return false;
  const normalize = (text: string) => text.toLowerCase().replace(/[^\p{L}\p{N}]/gu, '');
  const fragment = normalize(growing.text);
  const anchor = messages[at];
  return anchor.role === 'assistant' && !anchor.thought && fragment.length >= 32
    && normalize(anchor.text).includes(fragment);
}
