/**
 * State carried across an "Open as main chat" swap: the next Chat screen (a fresh mount keyed by
 * chat id) picks up the open chat panes and each mounted chat's scroll position so neither side
 * jumps back to the bottom.
 */
export type ScrollMark = {
  top: number;
  atBottom: boolean;
  /** The first message in view and how far below the top edge it starts: what is above it may come or go. */
  from?: { id: string; y: number };
};

const SWAP_SCROLL_TTL_MS = 10_000;

let pendingViews: { to: string; views: string[] } | null = null;
const liveScroll = new Map<string, () => ScrollMark | null>();
const pendingScroll = new Map<string, { mark: ScrollMark; at: number }>();

/** Registers a mounted chat's scroll reader so a main/pane swap can preserve its place. */
export function registerChatScroll(ids: string[], read: () => ScrollMark | null): () => void {
  for (const id of ids) liveScroll.set(id, read);
  return () => {
    for (const id of ids) {
      if (liveScroll.get(id) === read) liveScroll.delete(id);
    }
  };
}

/** Records the next main chat, its chat panes, and every mounted chat's current scroll position. */
export function beginPaneSwap(to: string, views: string[], now = Date.now()): void {
  pendingViews = { to, views };
  pendingScroll.clear();
  for (const [id, read] of liveScroll) {
    const mark = read();
    if (mark) pendingScroll.set(id, { mark, at: now });
  }
}

/** Consumes the swapped pane list when the target main chat mounts. */
export function takePaneSwap(id: string, hostedId?: string | null): string[] {
  const swap = pendingViews;
  if (!swap || (swap.to !== id && swap.to !== hostedId)) return [];
  pendingViews = null;
  return swap.views;
}

/** Consumes a saved scroll position from a recent swap once the chat's messages have rendered. */
export function takeSwapScroll(id: string, hostedId?: string | null, now = Date.now()): ScrollMark | null {
  for (const key of [id, hostedId]) {
    if (!key) continue;
    const entry = pendingScroll.get(key);
    if (!entry) continue;
    pendingScroll.delete(id);
    if (hostedId) pendingScroll.delete(hostedId);
    if (now - entry.at > SWAP_SCROLL_TTL_MS) return null;
    return entry.mark;
  }
  return null;
}
