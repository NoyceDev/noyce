import type { Chat } from './source';

/** The id Remote and the desktop use for a chat, or one of the other ids it answers to. */
export function chatMatches(chat: { id: string; hostedId?: string; aliasIds?: string[] }, id: string): boolean {
  return chat.id === id || chat.hostedId === id || Boolean(chat.aliasIds?.includes(id));
}

/**
 * Chats for the phone while the live link is down: the desktop's last snapshot (ids are the same
 * conversation ids the live list uses, no titles for privacy) joined with the copy saved on this
 * phone. A chat in both appears once, with its saved title and ownership; the rest are named by
 * their agent. A snapshot chat with an empty title has none. Titles seen over the live link are used before the agent name.
 */
export function mergeSnapshotChats(
  snapshot: Chat[],
  saved: Chat[],
  titles: Map<string, string>,
  agentName: (agent: string) => string,
): Chat[] {
  const savedById = new Map(saved.map((chat) => [chat.id, chat]));
  const seen = new Set<string>();
  const fromSnapshot: Chat[] = [];
  for (const chat of snapshot) {
    if (seen.has(chat.id)) continue;
    seen.add(chat.id);
    const copy = savedById.get(chat.id);
    if (copy) {
      savedById.delete(chat.id);
      fromSnapshot.push({ ...copy, ...chat, title: copy.title, hostedId: chat.hostedId ?? copy.hostedId, aliasIds: chat.aliasIds ?? copy.aliasIds, managed: chat.managed ?? copy.managed, state: 'idle' });
    } else {
      fromSnapshot.push({ ...chat, title: chat.title || titles.get(chat.id) || `${agentName(chat.agent)} chat` });
    }
  }
  return [...savedById.values(), ...fromSnapshot];
}
