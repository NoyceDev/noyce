// Side chats in the workspace: starting one from the selection toolbar, the pane shown while it
// starts (or why it could not), and the line in a side chat that links back to its main chat.
// The desktop plans, links and briefs it (crates/daemon/src/side_chat.rs); the launch itself is
// the normal one, so it is a real chat with its own agent.

import { type Dispatch, type SetStateAction, useEffect, useId, useRef, useState } from 'react';
import type { Chat, Message, Source } from '../data/source';
import { seedComposer } from '../shell/Composer';
import { agentName } from './format';
import { Icon } from './Icon';
import { provisionalSideChat, quoteMarkdown, type SideContext, sideChatError, sideChatRequests, sideChatTitle } from './side-chat';
import { putInChat } from './SendToAgent';

export type SideChatState = {
  /** The pane's chat id: a placeholder while starting, then the new chat's id. */
  key: string;
  main: Chat;
  quote: string;
  question?: string;
  /** A picture area sent from an open file, for the new chat's message box. */
  files?: File[];
  status: 'starting' | 'failed' | 'ready';
  message?: string;
  /** Set once the agent started, so Try again only redoes the link and brief. */
  startedId?: string;
  /** A stand-in row until the chat list has the new chat. */
  chat?: Chat;
};

const text = (value: unknown): string | undefined => (typeof value === 'string' && value.trim() ? value : undefined);

/** Puts a quote of `selected` into this chat's message box. False when no box took it. */
export function quoteIntoBox(chat: Pick<Chat, 'id' | 'conversationId'>, selected: string): boolean {
  const quote = quoteMarkdown(selected);
  return !quote || putInChat(chat, quote, []);
}

/**
 * Starting side chats from one workspace. `ask` makes room (the grid's "Replace which pane?"
 * when it is full), opens a pane that says it is starting, plans and launches the chat, links it
 * to the main chat, then swaps the pane to the real chat with the quote in its message box.
 */
export function useSideChats(deps: {
  source: Source;
  setChatViews: Dispatch<SetStateAction<string[]>>;
  activatePane: (pane: `chat:${string}`) => void;
  withRoom: (pane: null, label: string, open: () => void, cancel?: () => void) => void;
  onChanged?: () => void;
}) {
  const [sides, setSides] = useState<Record<string, SideChatState>>({});
  const latest = useRef(deps);
  latest.current = deps;
  const patch = (key: string, change: Partial<SideChatState>) => setSides((all) => (all[key] ? { ...all, [key]: { ...all[key], ...change } } : all));

  const start = async (key: string, main: Chat, quote: string, startedId?: string, question?: string, files: File[] = []) => {
    const { source } = latest.current;
    const agent = agentName(main.agent);
    let id = startedId;
    patch(key, { status: 'starting', message: undefined });
    if (!id) {
      try {
        const plan = await source.command(sideChatRequests(main.id).plan, 'side_chat_plan', 30000);
        id = await source.launch(String(plan.agent), String(plan.folder), text(plan.model), { effort: text(plan.effort), profileId: text(plan.profile_id) });
        if (!id) throw new Error(`${agent} did not start. Check that it is installed and signed in on your computer, then try again`);
      } catch (cause) {
        patch(key, { status: 'failed', message: sideChatError(cause, agent) });
        return;
      }
    }
    try {
      const linked = await source.command(sideChatRequests(main.id, id).link!, 'side_chat_linked', 60000);
      const title = text(linked.title) ?? sideChatTitle(main.title || main.project);
      const ready = id;
      if (question) {
        try {
          await source.send(ready, question);
        } catch {
          seedComposer(ready, question);
        }
      } else {
        seedComposer(ready, quote, files);
      }
      setSides((all) => {
        const { [key]: was, ...rest } = all;
        return { ...rest, [ready]: { ...(was ?? { main, quote }), key: ready, status: 'ready', startedId: ready, message: undefined, chat: provisionalSideChat(ready, main, title) } };
      });
      latest.current.setChatViews((ids) => ids.map((item) => (item === key ? ready : item)).filter((item, i, all) => all.indexOf(item) === i));
      latest.current.activatePane(`chat:${ready}`);
    } catch (cause) {
      patch(key, {
        status: 'failed',
        startedId: id,
        message: `The side chat started, but Noyce could not give it the main chat's brief: ${sideChatError(cause, agent)} Select Try again, or close this pane. The new chat stays in your chat list.`,
      });
    }
    latest.current.onChanged?.();
  };

  /** `selected` is text from the chat's history; `given` is a quote made from an open file, with its pictures. */
  const ask = (main: Chat, selected: string, question?: string, given?: { quote: string; files: File[] }) => new Promise<boolean>((resolve) => {
    const quote = given?.quote ?? quoteMarkdown(selected);
    const files = given?.files;
    latest.current.withRoom(null, `a side chat about ${main.title || main.project}`, () => {
      const key = `side-${Date.now().toString(36)}${Math.random().toString(36).slice(2, 6)}`;
      setSides((all) => ({ ...all, [key]: { key, main, quote, question, files, status: 'starting' } }));
      latest.current.setChatViews((ids) => [...ids, key]);
      latest.current.activatePane(`chat:${key}`);
      void start(key, main, quote, undefined, question, files);
      resolve(true);
    }, () => resolve(false));
  });

  const retry = (key: string) => {
    const side = sides[key];
    if (side) void start(key, side.main, side.quote, side.startedId, side.question, side.files);
  };

  return { sides, ask, retry };
}

/** The pane of a side chat that is starting, or could not start, with what to do next. */
export function SideChatStatus({ side, onRetry, onClose, position, paneId, dragHandle }: {
  side: SideChatState;
  onRetry: () => void;
  onClose: () => void;
  position?: React.CSSProperties;
  paneId: string;
  dragHandle: React.ReactNode;
}) {
  const title = sideChatTitle(side.main.title || side.main.project);
  const agent = agentName(side.main.agent);
  const demo = /^This is a demo\b/.test(side.message ?? '');
  return (
    <section className="panel chat chat-pane side-chat-status" data-pane={paneId} style={position} aria-label={`Chat pane: ${title}`} aria-busy={side.status === 'starting'}>
      <header className="diff-head chat-pane-head">
        {dragHandle}
        <span className="grow chat-pane-title">
          <b className="ellipsis">{title}</b>
          <span className="faint ellipsis">{agent} · {side.status === 'starting' ? 'Starting' : demo ? 'Demo' : 'Did not start'}</span>
        </span>
        <button type="button" className="icon-btn" aria-label={`Close chat pane: ${title}`} title="Close pane" onClick={onClose}><Icon name="close" size={16} /></button>
      </header>
      <div className="side-chat-status-body">
        {side.status === 'starting' ? (
          <p role="status">Starting {agent} in the main chat's folder, then giving it a short brief of the main chat. This can take a few seconds.</p>
        ) : (
          <div className={demo ? 'notice' : 'notice side-chat-failed'} role={demo ? 'status' : 'alert'}>
            <span className="grow">{demo ? 'The website demo cannot start agents, so this side chat stays empty. In Noyce on your computer, it starts a real chat with the same agent, folder and model, with your quote in its message box.' : side.message}</span>
            {!demo && <button type="button" className="btn sm" onClick={onRetry}>Try again</button>}
          </div>
        )}
        {side.question && <p className="side-chat-quote">{side.question}</p>}
        {side.quote && <>
          <p className="faint side-chat-quote-label">Your quote</p>
          <blockquote className="side-chat-quote">{side.quote.replace(/^> ?/gm, '').trim()}</blockquote>
        </>}
      </div>
    </section>
  );
}

/** In a side chat: which chat it is about, with a way back, and that the first message carries the brief. */
export function SideChatBanner({ source, chat, messages, onOpenChat }: { source: Source; chat: Chat; messages: Message[] | null; onOpenChat?: (id: string) => void }) {
  const [info, setInfo] = useState<{ mainId: string; mainTitle: string; briefPending: boolean } | null>(null);
  const sent = (messages ?? []).some((m) => m.role === 'user');
  const looksSide = /^Side chat: /.test(chat.title);
  useEffect(() => {
    if (!looksSide) { setInfo(null); return; }
    let live = true;
    source.command({ type: 'side_chat_info', session_id: chat.hostedId || chat.id }, 'side_chat_info', 10000)
      .then((r) => {
        if (!live) return;
        const mainId = text(r.main_id);
        setInfo(mainId ? { mainId, mainTitle: text(r.main_title) ?? 'the main chat', briefPending: r.brief_pending === true } : null);
      })
      .catch(() => { if (live) setInfo(null); });
    return () => { live = false; };
  }, [source, chat.id, chat.hostedId, looksSide, sent]);
  if (!info) return null;
  return (
    <p className="side-chat-banner" role="note">
      <span className="grow">
        Side chat about <b>{info.mainTitle}</b>{/[.!?]$/.test(info.mainTitle) ? ' ' : '. '}{info.briefPending ? 'Your first message also gives the agent a short brief of the main chat. It is told to answer questions and not change files unless you ask.' : 'The agent has a brief of the main chat and is told not to change files unless you ask.'}
      </span>
      {onOpenChat && <button type="button" className="btn sm" onClick={() => onOpenChat(info.mainId)}>Open main chat</button>}
    </p>
  );
}

/**
 * Above a side chat's first message: the context the desktop sent with it, folded to one line.
 * Opening it shows the brief of the main chat (passed in rendered, as `children`).
 */
export function SideContextChip({ context, children }: { context: SideContext; children: React.ReactNode }) {
  const [open, setOpen] = useState(false);
  const panel = useId();
  const title = context.mainTitle || 'the main chat';
  return (
    <div className={`side-context${open ? ' open' : ''}`}>
      <button type="button" className="side-context-chip" aria-expanded={open} aria-controls={panel} onClick={() => setOpen((v) => !v)}
        title={open ? 'Hide the brief of the main chat' : 'Show the brief of the main chat that Noyce sent with this message'}>
        <Icon name="chats" size={14} />
        <span className="side-context-label">Context from main chat</span>
        <span className="side-context-title ellipsis">{title}</span>
        <Icon name={open ? 'chevronUp' : 'chevronDown'} size={14} />
      </button>
      {open && (
        <div id={panel} className="side-context-body" role="region" aria-label={`Brief of ${title}`}>
          <p className="faint">Noyce sent this brief to the agent with your first message, and told it to answer questions without changing files unless you ask.</p>
          {children}
        </div>
      )}
    </div>
  );
}
