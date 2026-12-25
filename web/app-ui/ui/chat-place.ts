// Where a chat stands in the list: pinned on top, snoozed until later, archived. The computer keeps
// it and brings a snoozed chat back; here are only the words, the order and the times offered.
import type { Chat, Source } from '../data/source';
import { formatWhen } from '../screens/automations/scheduleForm';

export type PlaceAction = 'pin' | 'unpin' | 'snooze' | 'unsnooze' | 'archive' | 'restore';

export const isSnoozed = (chat: Pick<Chat, 'snoozedUntil'>, now = Date.now()): boolean =>
  Boolean(chat.snoozedUntil) && Date.parse(chat.snoozedUntil!) > now;

/** Pinned chats first, then the newest. */
export const byPlace = (a: Pick<Chat, 'pinned' | 'lastAt'>, b: Pick<Chat, 'pinned' | 'lastAt'>): number =>
  Number(Boolean(b.pinned)) - Number(Boolean(a.pinned)) || (Date.parse(b.lastAt) || 0) - (Date.parse(a.lastAt) || 0);

/** "Tomorrow 09:00", on this device's clock. */
export const backAt = (iso: string, now = new Date()): string => formatWhen(new Date(iso), now);

/** The times a chat can be snoozed until, in this device's time zone. */
export function snoozeChoices(now = new Date()): { label: string; at: Date }[] {
  const morning = (days: number) => new Date(now.getFullYear(), now.getMonth(), now.getDate() + days, 9);
  const later = new Date(now.getFullYear(), now.getMonth(), now.getDate(), now.getHours() + 3);
  // Monday; on a Monday the one after.
  const monday = morning((8 - now.getDay()) % 7 || 7);
  return [
    // Late in the evening "later today" is already tomorrow.
    ...(later.getDate() === now.getDate() ? [{ label: 'Later today', at: later }] : []),
    { label: 'Tomorrow', at: morning(1) },
    // On a Sunday next week starts tomorrow.
    ...(monday.getTime() === morning(1).getTime() ? [] : [{ label: 'Next week', at: monday }]),
  ];
}

/** A time as the value a datetime-local field shows. */
export const localInput = (at: Date): string => new Date(at.getTime() - at.getTimezoneOffset() * 60000).toISOString().slice(0, 16);

export const placeChat = (source: Pick<Source, 'command'>, id: string, action: PlaceAction, until?: Date): Promise<unknown> =>
  source.command({ type: 'chat_presentation', session_id: id, action, ...(until && { until: until.toISOString() }) }, 'chat_presentation_ack');

/** What is said after an action that takes a chat off its place, and what takes it back. */
export function placeUndo(action: string, until?: string): { text: string; undo: PlaceAction } | null {
  if (action === 'archive') return { text: 'Chat archived.', undo: 'restore' };
  if (action === 'unpin') return { text: 'Chat unpinned.', undo: 'pin' };
  if (action === 'snooze') return { text: `Chat snoozed${until ? ` until ${backAt(until).replace(/^T/, 't')}` : ''}.`, undo: 'unsnooze' };
  return null;
}
