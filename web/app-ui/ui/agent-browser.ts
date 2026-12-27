// An agent keeps the browser of its chat while the person looks at something else: which chats'
// agents used it lately, the pane they use, and the requests that wait for a chat.
import { useCallback, useEffect, useRef, useState } from 'react';
import { useDataChanged } from '../data/changes';
import type { Source } from '../data/source';
import type { BrowserReply, BrowserRequest } from './BrowserPane';
import type { PaneAgentRequest } from './pane-agent';

/** How long the browser of a chat stays after its agent last used it while the chat is not on screen. */
export const KEEP_MS = 10 * 60_000;
const lastUse = new Map<string, number>();
export const agentUsedBrowser = (chatId: string) => { lastUse.set(chatId, Date.now()); };
export const agentUsesBrowser = (chatId: string) => Date.now() - (lastUse.get(chatId) ?? -Infinity) < KEEP_MS;
/** The chats whose agents used the browser lately, the latest first. */
export const agentBrowserChats = () => [...lastUse].filter(([id]) => agentUsesBrowser(id)).sort((a, b) => b[1] - a[1]).map(([id]) => id);

export const workspaceResourcesKey = (chatId: string) => `noyce-workspace-resources:${chatId}`;
type StoredView = { id: string; url: string };
/** The browser pane agents use in a chat (its first), as the chat saved it. Without one it is added, so the chat shows it when it opens. */
export function agentPaneOf(chatId: string): StoredView {
  const key = workspaceResourcesKey(chatId);
  let stored: { version?: number; browsers?: unknown } | null = null;
  try { stored = JSON.parse(localStorage.getItem(key) || 'null'); } catch { /* Starts anew below. */ }
  const kept = stored?.version === 1 ? stored : { version: 1 };
  const first = Array.isArray(kept.browsers) ? kept.browsers[0] as Partial<StoredView> | undefined : undefined;
  if (typeof first?.id === 'string' && /^[a-zA-Z0-9:_-]{1,80}$/.test(first.id)) return { id: first.id, url: typeof first.url === 'string' ? first.url : '' };
  const added = { id: crypto.randomUUID(), url: '' };
  try { localStorage.setItem(key, JSON.stringify({ ...kept, browsers: [added] })); } catch { /* It works until the window closes. */ }
  return added;
}

const MOVED = 'The user opened or left this chat while the action ran, so its result is not known. The browser and its tabs are still there: look at the tab, then go on.';

/**
 * Picks up what the agent of one chat asks of the browser. `take` gets each request first and
 * returns true when it answers it itself (the pane actions).
 */
export function useAgentRequests(source: Source, session: string, enabled: boolean, take: (request: BrowserRequest | PaneAgentRequest) => boolean, onExpired: () => void) {
  const [agent, setAgent] = useState<BrowserRequest | null>(null);
  const open = useRef<string | null>(null);
  const latest = useRef({ take, onExpired });
  latest.current = { take, onExpired };
  const look = useRef<() => void>(() => undefined);
  const send = useCallback((id: string, reply: BrowserReply | { untouched: true }) => source.command({ type: 'browser_reply', session_id: session, id, ...reply }, 'browser_reply', 3000), [source, session]);
  useEffect(() => {
    if (!enabled) return;
    let alive = true;
    let timer = 0;
    let asking = false;
    let again = false;
    const poll = async () => {
      window.clearTimeout(timer);
      if (asking) { again = true; return; }
      asking = true;
      again = false;
      try {
        const reply = await source.command({ type: 'browser_poll', session_id: session }, 'browser_poll', 3000);
        const queued = reply.request as BrowserRequest | PaneAgentRequest | null;
        // Taken for a view that is gone by now: the next one gets it, as it was.
        if (!alive) { if (queued) void send(queued.id, { untouched: true }).catch(() => undefined); return; }
        const pending = queued && !latest.current.take(queued) ? queued as BrowserRequest : null;
        if (pending) open.current = pending.id;
        setAgent((current) => pending ?? (current?.id === reply.active_id ? current : null));
      } catch { /* Keep browsing while the daemon reconnects. */ }
      asking = false;
      // A minimized window hears of a request through the change notice.
      if (alive) timer = window.setTimeout(poll, again ? 0 : document.hidden ? 5000 : 500);
    };
    look.current = () => void poll();
    timer = window.setTimeout(poll, 0);
    return () => {
      alive = false;
      look.current = () => undefined;
      window.clearTimeout(timer);
      if (open.current) void send(open.current, { error: MOVED }).catch(() => undefined);
      open.current = null;
    };
  }, [source, session, enabled, send]);
  useDataChanged(enabled ? source : null, ['browser'], () => look.current(), 0);
  const reply = useCallback((id: string, answer: BrowserReply) => {
    if (open.current === id) open.current = null;
    setAgent((current) => current?.id === id ? null : current);
    void send(id, answer).catch(() => latest.current.onExpired());
  }, [send]);
  return { agent, reply };
}
