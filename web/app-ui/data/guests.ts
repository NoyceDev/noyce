// People the owner of this computer lets see a chat (`crates/daemon/src/guest_link.rs`). Only the
// console on the computer itself manages them: a phone or a guest has no way to it.
import type { DesktopApi } from './source';

export type GuestLevel = 'view' | 'suggest';
export type Guest = {
  id: string; name: string; level: GuestLevel;
  state: 'invited' | 'asking' | 'in' | 'ended';
  /** Seconds since 1970. */
  created_at: number; ends_at: number;
  /** Their browser is connected now. */
  here: boolean;
  /** While they ask to come in: the code their browser shows too. */
  code: string | null;
};
export type Suggestion = { id: string; guest: string; name: string; text: string };
export type Guests = { guests: Guest[]; suggestions: Suggestion[] };

export const GUEST_LEVELS: { id: GuestLevel; label: string; hint: string }[] = [
  { id: 'view', label: 'View', hint: 'They read the chat. They cannot write in it.' },
  { id: 'suggest', label: 'Suggest', hint: 'They also write messages. Nothing reaches the agent until you send it.' },
];
export const GUEST_HOURS: { hours: number; label: string }[] = [
  { hours: 1, label: '1 hour' }, { hours: 24, label: '1 day' }, { hours: 24 * 7, label: '7 days' }, { hours: 24 * 30, label: '30 days' },
];

export const guestsOf = (api: DesktopApi, chat: string): Promise<Guests> => api.get<Guests>(`guests?chat=${encodeURIComponent(chat)}`);
export const guestDo = <T,>(api: DesktopApi, op: string, fields: object): Promise<T> => api.post<T>('guests', { op, ...fields });

/** A code the way people read it out: in two groups. */
export const spokenCode = (code: string): string => code.replace(/^(\d{3})(\d{3})$/, '$1 $2');

/** The day and time access ends, or the time alone when that is today. */
export function until(seconds: number, now = new Date()): string {
  const at = new Date(seconds * 1000);
  const time = at.toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' });
  return at.toDateString() === now.toDateString() ? time : `${at.toLocaleDateString([], { day: 'numeric', month: 'short' })}, ${time}`;
}

/** What to say about a guest in one line. */
export function guestStatus(guest: Guest): string {
  switch (guest.state) {
    case 'invited': return `Link not used yet. It works until ${until(guest.ends_at)}.`;
    case 'asking': return guest.here ? 'Asks to come in' : 'Asked to come in, and is not connected now';
    case 'in': return `${guest.here ? 'Here now' : 'Not here now'}. Access until ${until(guest.ends_at)}.`;
    case 'ended': return 'Access ended';
    default: return 'Not known';
  }
}
