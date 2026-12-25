import type { Message } from './source';

/** What the computer says about the message an agent is writing (`message_being_written`). */
export type Written = { hosted: boolean; at: number; /** Null: as before. */ text: string | null; stored?: boolean; /** The newest reply in the chat's history. */ last?: string | null };

/** A reply still being written, and the newest finished one it comes after. */
export type Growing = { text: string; last: string | null };

/** What to show after an answer; `leave` when it will be replaced or was given up, and may stay only a moment longer. */
export function nextGrowing(now: Growing | null, answer: Written, text: string): { show: Growing | null; leave: boolean } {
  if (!answer.stored && text) return { show: { text, last: answer.last ?? null }, leave: false };
  return { show: now, leave: now !== null };
}

/** Whether the finished message is in the chat: then it is shown instead, in the same drawing. */
export function isFinished(growing: Growing, messages: readonly Message[]): boolean {
  const at = growing.last === null ? -1 : messages.findLastIndex((m) => m.id === growing.last);
  if (growing.last !== null && at < 0) return false;
  return messages.slice(at + 1).some((m) => m.role === 'assistant' && !m.thought);
}
