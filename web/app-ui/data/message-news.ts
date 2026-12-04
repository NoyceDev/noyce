// Which change notices mean an open chat has new messages. The desktop announces them the moment
// it stores what an agent wrote (topic `messages`, naming each chat under every id it goes by).
import type { DataChange } from './changes';

/** True when `change` brings new messages for a chat known by any of `ids`. */
export function hasMessagesFor(change: DataChange, ...ids: (string | null | undefined)[]): boolean {
  if (change.topics.includes('*')) return true;
  if (!change.topics.includes('messages')) return false;
  const chats = change.chats || [];
  return chats.includes('*') || ids.some((id) => Boolean(id) && chats.includes(id as string));
}
