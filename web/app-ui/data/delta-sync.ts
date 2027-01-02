// Pure delta-merge helpers for P7 phone local store + delta sync.
import type { Chat, Message } from './source';

/**
 * The chats of a list. A subagent comes inside its chat (`subagents`) and is never a chat of its
 * own: a computer on an older Noyce still sends some as rows, and a list saved from one holds them.
 */
export function chatsOnly(list: Chat[]): Chat[] {
  return list.some((c) => c.parentSessionId) ? list.filter((c) => !c.parentSessionId) : list;
}

export function mergeSessionsDelta<R>(
  cached: Chat[],
  reply: { sessions?: R[]; deleted?: unknown; delta?: unknown },
  fromRow: (row: R) => Chat,
): Chat[] {
  const incoming = chatsOnly((reply.sessions || []).map(fromRow));
  if (reply.delta !== true) return incoming;
  const byId = new Map<string, Chat>(chatsOnly(cached).map((c) => [c.id, c]));
  if (Array.isArray(reply.deleted)) {
    for (const id of reply.deleted) {
      if (typeof id === 'string') byId.delete(id);
    }
  }
  for (const c of incoming) byId.set(c.id, c);
  return [...byId.values()].sort((a, b) => Date.parse(b.lastAt) - Date.parse(a.lastAt));
}

export function mergeMessagesDelta(
  cached: Message[],
  incoming: Message[],
  delta: boolean,
  deletedIds: string[] = [],
): Message[] {
  if (!delta) return incoming;
  const deleted = new Set(deletedIds);
  const byId = new Map<string, Message>();
  const order: string[] = [];
  for (const m of cached) {
    if (deleted.has(m.id)) continue;
    byId.set(m.id, m);
    order.push(m.id);
  }
  for (const m of incoming) {
    if (deleted.has(m.id)) continue;
    if (!byId.has(m.id)) order.push(m.id);
    byId.set(m.id, m);
  }
  const merged = order.map((id) => byId.get(id)!);
  if (merged.every((m) => typeof m.seq === 'number')) {
    merged.sort((a, b) => (a.seq as number) - (b.seq as number));
  }
  return merged.slice(-600);
}
