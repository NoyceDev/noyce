// The last page of the chats read most recently, in memory only, so going back to one shows it at
// once while the newest page is read behind it. Only messages are kept: what a chat is doing now
// (working, waiting for you) always comes from the list and the computer.
import { type ChangeFeed, onDataChange } from './changes';
import { conversationKey } from './snapshot-chats';
import { CHAT_PAGE, type Connection, type Message } from './source';

const KEPT = 20;

type Reader = ChangeFeed & { connection?: Pick<Connection, 'state' | 'desktopId' | 'onChange'> };
type Ids = Parameters<typeof conversationKey>[0];

const kept = new WeakMap<Reader, Map<string, Message[]>>();

/** Per computer: another one can have a chat under the same id. */
const keyOf = (source: Reader, chat: Ids) => `${source.connection?.desktopId ?? ''}\n${conversationKey(chat)}`;

export function recentMessages(source: Reader, chat: Ids): Message[] | null {
  return kept.get(source)?.get(keyOf(source, chat)) ?? null;
}

export function keepRecent(source: Reader, chat: Ids, messages: Message[]): void {
  let pages = kept.get(source);
  if (!pages) {
    pages = new Map();
    kept.set(source, pages);
    // A deleted chat must not come back from here, nor one from another profile. After a lost
    // connection (`*`) either may have happened unheard.
    onDataChange(source, (change) => {
      if (change.deleted?.length || change.topics.includes('profiles') || change.topics.includes('*')) forgetRecent(source);
    });
    let desktop = source.connection?.desktopId;
    source.connection?.onChange(() => {
      const { state, desktopId } = source.connection!;
      if (state === 'signed-out' || desktopId !== desktop) forgetRecent(source);
      desktop = desktopId;
    });
  }
  const key = keyOf(source, chat);
  pages.delete(key);
  pages.set(key, messages.slice(-CHAT_PAGE));
  if (pages.size > KEPT) pages.delete(pages.keys().next().value as string);
}

/** Drops every kept chat. */
export function forgetRecent(source: Reader): void {
  kept.get(source)?.clear();
}
