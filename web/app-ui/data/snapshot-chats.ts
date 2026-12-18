import type { Chat } from './source';

type ChatIds = { id: string; conversationId?: string; hostedId?: string; aliasIds?: string[] };

/** The id Remote and the desktop use for a chat, or one of the other ids it answers to. */
export function chatMatches(chat: ChatIds, id: string): boolean {
  return chat.id === id || chat.conversationId === id || chat.hostedId === id || Boolean(chat.aliasIds?.includes(id));
}

/**
 * The key for what belongs to one conversation (drafts, panes, state reset when the chat changes):
 * it stays the same while the chat's listed id moves from its host to the agent's own session.
 */
export function conversationKey(chat: ChatIds): string {
  return chat.conversationId || chat.id;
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
  const remaining = new Map(saved.map((chat) => [chat.id, chat]));
  // A saved copy keyed by an older native id still merges: match through host and alias ids both ways.
  const findSaved = (chat: Chat): Chat | undefined => {
    const direct = remaining.get(chat.id);
    if (direct) return direct;
    for (const copy of remaining.values()) if (chatMatches(chat, copy.id) || chatMatches(copy, chat.id)) return copy;
    return undefined;
  };
  const seen = new Set<string>();
  const fromSnapshot: Chat[] = [];
  for (const chat of snapshot) {
    if (seen.has(chat.id)) continue;
    seen.add(chat.id);
    const copy = findSaved(chat);
    if (copy) {
      remaining.delete(copy.id);
      fromSnapshot.push({ ...copy, ...chat, title: copy.title, hostedId: chat.hostedId ?? copy.hostedId, aliasIds: chat.aliasIds ?? copy.aliasIds, managed: chat.managed ?? copy.managed, state: 'idle' });
    } else {
      fromSnapshot.push({ ...chat, title: chat.title || titles.get(chat.id) || `${agentName(chat.agent)} chat` });
    }
  }
  return [...remaining.values(), ...fromSnapshot];
}
