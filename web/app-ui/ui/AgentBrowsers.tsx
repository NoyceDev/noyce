// The browsers of chats that are not on screen. Their agents go on in the same tabs, signed in as
// the person is, and the chat shows them again when it opens.
import { useEffect, useRef, useState } from 'react';
import type { Chat, Source } from '../data/source';
import { useDataChanged } from '../data/changes';
import { chatMatches } from '../data/snapshot-chats';
import { agentBrowserChats, agentPaneOf, agentUsedBrowser, KEEP_MS, useAgentRequests } from './agent-browser';
import { BrowserPane, desktopBrowser } from './BrowserPane';
import { isPaneAgentRequest } from './pane-agent';

export type BrowserJob = { session_id: string; action?: string; claimed?: boolean };
/** At most this many chats keep their browser without being on screen. */
const MOST = 3;
/** The window that shows the chat takes a request first; only one it leaves is picked up here. */
const LEFT_MS = 800;

/** The browser actions agents wait for in any chat. Asking also tells Noyce that this window is here. */
export function useBrowserJobs(source: Source, enabled: boolean): BrowserJob[] {
  const [jobs, setJobs] = useState<BrowserJob[]>([]);
  const load = useRef<() => void>(() => undefined);
  const on = enabled && source.kind === 'local' && Boolean(desktopBrowser());
  useEffect(() => {
    if (!on) { setJobs([]); return; }
    let live = true;
    let inFlight = false;
    let quiet = 0;
    load.current = () => {
      if (inFlight) return;
      inFlight = true;
      quiet = 0;
      source.command({ type: 'browser_waiting' }, 'browser_waiting', 3000)
        .then((reply) => { if (live) setJobs((shown) => { const next = Array.isArray(reply.waiting) ? reply.waiting as BrowserJob[] : []; return shown.length || next.length ? next : shown; }); })
        .catch(() => { /* The pane keeps working while the daemon reconnects. */ })
        .finally(() => { inFlight = false; });
    };
    load.current();
    // Minimized, the change notice brings the news; this only says that the window is still here.
    const timer = window.setInterval(() => { quiet += 1; if (!document.hidden || quiet >= 15) load.current(); }, 2000);
    return () => { live = false; load.current = () => undefined; window.clearInterval(timer); };
  }, [source, on]);
  useDataChanged(on ? source : null, ['browser'], () => load.current(), 0);
  return jobs;
}

export function AgentBrowsers({ source, chats, activeChat, jobs }: { source: Source; chats: Chat[] | null; activeChat: string | null; jobs: BrowserJob[] }) {
  const [, setTick] = useState(0);
  const all = (chats ?? []).flatMap((chat) => [chat, ...chat.subagents]);
  const shown = (chat: Chat) => activeChat !== null && chatMatches(chat, activeChat);
  const left = jobs.filter((job) => !job.claimed && !job.action?.startsWith('pane')).map((job) => job.session_id).join(',');
  const pick = useRef<() => void>(() => undefined);
  pick.current = () => {
    for (const id of left.split(',')) {
      const chat = all.find((item) => chatMatches(item, id));
      if (chat && !shown(chat)) agentUsedBrowser(chat.id);
    }
    setTick((n) => n + 1);
  };
  useEffect(() => {
    if (!left) return;
    const timer = window.setTimeout(() => pick.current(), LEFT_MS);
    return () => window.clearTimeout(timer);
  }, [left]);
  useEffect(() => {
    const timer = window.setInterval(() => { if (agentBrowserChats().length) setTick((n) => n + 1); }, KEEP_MS / 10);
    return () => window.clearInterval(timer);
  }, []);
  if (source.kind !== 'local' || !desktopBrowser()) return null;
  const kept = agentBrowserChats().map((id) => all.find((chat) => chat.id === id)).filter((chat): chat is Chat => Boolean(chat) && !shown(chat!)).slice(0, MOST);
  return <>{kept.map((chat) => <KeptBrowser key={chat.id} source={source} chat={chat} />)}</>;
}

function KeptBrowser({ source, chat }: { source: Source; chat: Chat }) {
  const [view] = useState(() => agentPaneOf(chat.id));
  const answer = useRef<(id: string, reply: { error: string }) => void>(() => undefined);
  const { agent, reply } = useAgentRequests(source, chat.hostedId || chat.id, true, (request) => {
    agentUsedBrowser(chat.id);
    if (!isPaneAgentRequest(request)) return false;
    answer.current(request.id, { error: 'This chat is not on screen, so its panes cannot be arranged. The browser works without that. Ask the user to open this chat to see its panes.' });
    return true;
  }, () => undefined);
  answer.current = reply;
  // Laid out at a usual window size, beside the screen: pages need a size to be read and clicked.
  return <div aria-hidden="true" inert className="kept-browser">
    <BrowserPane paneId={view.id} initialUrl={view.url} hidden source={source} chat={chat} agent={agent} onAgentReply={reply} onClose={() => undefined} layoutControl={null} />
  </div>;
}
