import type { Chat, SwitchResult } from '../data/source';
import { renamePane, type Layout } from '../ui/workspace-layout';

/** Extracts a non-empty target session id from a switch response. */
export function switchedSessionId(result: SwitchResult): string | null {
  const id = result?.sessionId?.trim();
  return id ? id : null;
}

/** Replaces a switched pane chat id in place without introducing duplicates. */
export function replaceSwitchedChatView(views: string[], fromId: string, toId: string): string[] {
  const next: string[] = [];
  for (const id of views) {
    const mapped = id === fromId ? toId : id;
    if (!next.includes(mapped)) next.push(mapped);
  }
  return next;
}

/** Updates split-pane views and grid placement when a secondary chat pane switches sessions. */
export function applySwitchedChatPane({ fromId, toId, views, layout }: {
  fromId: string;
  toId: string | null;
  views: string[];
  layout: Layout;
}): { changed: boolean; views: string[]; layout: Layout } {
  if (!toId || toId === fromId) return { changed: false, views, layout };
  return {
    changed: true,
    views: replaceSwitchedChatView(views, fromId, toId),
    layout: renamePane(layout, `chat:${fromId}`, `chat:${toId}`),
  };
}

/** Keeps the active chat visible under its switched route id while the list refreshes. */
export function carrySwitchedChat(chat: Chat, toId: string): { route: string; chat: Chat; misses: number } {
  return { route: toId, chat: { ...chat, id: toId }, misses: 0 };
}
