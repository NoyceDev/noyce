// What the console says about the copies of the chats that Noyce keeps around updates. Pure, so
// each case can be tested. Which copy fits is decided in Rust (crates/store/src/copies.rs).
import { bytes } from './format';

export interface ChatCopy {
  name: string;
  /** `before`: made before an update. `aside`: what the person had when going back to a copy. */
  kind: 'before' | 'aside';
  version: string;
  made_at: string;
  bytes: number;
  /** Whether this version can go back to it. */
  readable: boolean;
}

export interface ChatCopies {
  copies: ChatCopy[];
  bytes: number;
  /** A newer version changed the chats, and this copy is from before that. */
  offer: string | null;
  /** The copy that fits the version About can go back to. */
  back: string | null;
  /** Noyce goes back to this one when it starts again. */
  waiting: string | null;
  problem: string | null;
}

export const copyDate = (copy: ChatCopy): string => new Date(copy.made_at).toLocaleString([], { dateStyle: 'long', timeStyle: 'short' });

export const findCopy = (status: ChatCopies | null, name: string | null): ChatCopy | undefined => status?.copies.find((copy) => copy.name === name);

export function copiesText(status: ChatCopies): string {
  const what = 'Before an update changes how your chats are stored, Noyce keeps a copy of them on this computer.';
  const n = status.copies.length;
  if (!n) return `${what} There is none yet.`;
  return `${what} ${n === 1 ? 'One copy takes' : `${n} copies take`} ${bytes(status.bytes)}. The newest two stay for 30 days. What you delete, such as a chat, stays in the copies that already hold it, until they go.`;
}

export function copyText(copy: ChatCopy): string {
  const why = copy.kind === 'before'
    ? `From before the update to Noyce ${copy.version}.`
    : 'What you had when you went back to an older copy. It stays until you delete it.';
  return `${why} ${bytes(copy.bytes)}.${copy.readable ? '' : ' Only a newer version of Noyce can open it.'}`;
}

/** What happens when the person goes back to `copy`. The desktop app starts Noyce again by itself. */
export function goBackText(inApp: boolean): string {
  return `Your chats and settings become what they were then, and chats you deleted since then come back. What you have now is kept as a copy beside it. ${inApp ? 'Noyce restarts for this, which can take a few minutes with many chats.' : 'Noyce stops for this. Start it again to finish.'}`;
}

/** Said before a chat is deleted for good while `n` copies still hold messages of it. Empty when none does. */
export function stillInCopies(n: number, of: 'it' | 'them', here: boolean): string {
  if (!n) return '';
  return ` Messages from ${of} are still in ${n === 1 ? 'one copy' : `${n} copies`} of your chats, which you can delete in Settings > About${here ? '' : ' on your computer'}.`;
}
