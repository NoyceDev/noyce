// One way for every view to stay current. The desktop announces each change it makes (a chat
// deleted, a project archived, a task saved) to every open window and paired device; a view
// names the kinds of data it shows and reloads when a change names one of them. The window
// that made a change also announces it here at once, so it never waits for the round trip.
import { useEffect, useRef } from 'react';

/**
 * Kinds of data a change can name. `*` means "reload everything" (after a reconnect, or when
 * changes were missed).
 */
export type DataTopic =
  | 'chats' | 'projects' | 'activity' | 'approvals' | 'worktrees' | 'git' | 'graph'
  | 'settings' | 'devices' | 'mcp' | 'plugins' | 'ssh' | 'profiles' | 'cloud' | 'limits'
  | 'workers' | 'orchestration' | 'tasks' | 'automations' | 'bots' | 'messages' | 'jake' | 'browser' | 'guests' | 'desktop' | '*';

export type DataChange = {
  topics: string[];
  /** Chats this change deleted, so open panes can say so at once. */
  deleted?: string[];
  /** Chats with new messages (topic `messages`), under every id they go by; `*` means any chat. */
  chats?: string[];
};


type Listener = (change: DataChange) => void;

/** What a data source offers: a feed of changes made anywhere (other windows, the phone). */
export interface ChangeFeed {
  onDataChanged?(fn: Listener): () => void;
}

class ChangeHub {
  private listeners = new Set<Listener>();
  private attached = false;
  /** Chats deleted while this app was open, from here or from another device. */
  readonly deleted = new Set<string>();

  private readonly feed: ChangeFeed;

  constructor(feed: ChangeFeed) { this.feed = feed; }

  on(fn: Listener): () => void {
    this.listeners.add(fn);
    if (!this.attached && this.feed.onDataChanged) {
      this.attached = true;
      // Kept for the life of the source: the app listens from start to finish.
      this.feed.onDataChanged((change) => this.emit(change));
    }
    return () => { this.listeners.delete(fn); };
  }

  emit(change: DataChange) {
    for (const id of change.deleted || []) this.deleted.add(id);
    for (const fn of [...this.listeners]) {
      try { fn(change); } catch { /* one view failing must not stop the others */ }
    }
  }
}

const hubs = new WeakMap<object, ChangeHub>();

function hubFor(source: ChangeFeed): ChangeHub {
  let hub = hubs.get(source);
  if (!hub) { hub = new ChangeHub(source); hubs.set(source, hub); }
  return hub;
}

/** True when `change` names any of `topics`. */
export function touches(change: DataChange, topics: readonly string[]): boolean {
  return change.topics.includes('*') || change.topics.some((topic) => topics.includes(topic));
}

/** Tells every view in this window that the action just made a change (it already succeeded). */
export function announceChange(source: ChangeFeed, topics: DataTopic[], deleted: string[] = []): void {
  hubFor(source).emit({ topics, deleted });
}

/** Listens for changes, without a component (tests, data helpers). Returns the stop function. */
export function onDataChange(source: ChangeFeed, fn: Listener): () => void {
  return hubFor(source).on(fn);
}

/** True when this chat was deleted while the app was open, here or on another device. */
export function wasDeleted(source: ChangeFeed, ...ids: (string | null | undefined)[]): boolean {
  const deleted = hubFor(source).deleted;
  return ids.some((id) => Boolean(id) && deleted.has(id as string));
}

/**
 * Runs `reload` whenever a change names one of `topics`. Several changes close together run it
 * once (`delayMs` after the last), so a burst of announcements is one reload. A steady stream
 * (an agent writing a long reply) still runs it at least every `max(4 * delayMs, 1 s)`.
 */
export function useDataChanged(source: ChangeFeed | null | undefined, topics: readonly DataTopic[], reload: (change: DataChange) => void, delayMs = 60): void {
  const latest = useRef(reload);
  latest.current = reload;
  const key = topics.join(',');
  useEffect(() => {
    // Screens shown without a data source (a settings panel given only the desktop API) hear nothing.
    if (!source) return undefined;
    const wanted = key.split(',');
    let timer: number | undefined;
    let pending: DataChange | null = null;
    let firstAt = 0;
    const stop = hubFor(source).on((change) => {
      if (!touches(change, wanted)) return;
      const now = Date.now();
      if (!pending) firstAt = now;
      pending = pending ? { topics: [...pending.topics, ...change.topics], deleted: [...(pending.deleted || []), ...(change.deleted || [])], chats: [...(pending.chats || []), ...(change.chats || [])] } : change;
      window.clearTimeout(timer);
      const wait = Math.max(0, Math.min(delayMs, firstAt + Math.max(4 * delayMs, 1000) - now));
      timer = window.setTimeout(() => { const run = pending!; pending = null; latest.current(run); }, wait);
    });
    return () => { stop(); window.clearTimeout(timer); };
  }, [source, key, delayMs]);
}
