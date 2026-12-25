// Going to a message that is not loaded: the messages around it are read and shown in place of the
// newest ones, without drawing everything between. Scrolling on joins them up again, and one
// button leads back to the newest messages. The search across chats and Find in chat both use it.
import { createContext, type RefObject, useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { CHAT_PAGE, type Message, type Source } from '../data/source';

/** Messages read before the one gone to, so it shows in its context. */
const LEAD = 40;

/** The message being shown to the person: folded steps and cut-off text around it open. */
export const Shown = createContext<{ id: string } | null>(null);

const unique = (messages: Message[]): Message[] => {
  const seen = new Set<string>();
  return messages.filter((m) => !seen.has(m.id) && seen.add(m.id));
};

interface Options {
  source: Source;
  chatId: string;
  /** Changes when another conversation takes the screen. */
  conversation: string;
  /** What is loaded up to the newest message. */
  loaded: Message[] | null;
  scroller: RefObject<HTMLDivElement | null>;
  /** Whether new messages are followed at the end of the chat. */
  atBottom: RefObject<boolean>;
  /** Scroll height before messages are added above, so the view stays where it is. */
  keepFrom: RefObject<number | null>;
  /** Makes `messages` the loaded history up to the newest message; `more`: older ones exist. */
  join: (messages: Message[], more: boolean) => void;
  onError: (text: string) => void;
}

export function useChatWindow({ source, chatId, conversation, loaded, scroller, atBottom, keepFrom, join, onError }: Options) {
  // Messages shown apart from the newest ones; null while the chat is read from its end.
  const [apart, setApart] = useState<{ messages: Message[]; more: boolean } | null>(null);
  const [shown, setShown] = useState<{ id: string } | null>(null);
  const held = useRef(false);
  const busy = useRef(false);
  const now = useRef({ loaded, apart, chatId });
  now.current = { loaded, apart, chatId };
  const turn = useRef(0);
  useEffect(() => { turn.current += 1; busy.current = false; setApart(null); setShown(null); }, [conversation]);

  /** Shows `messages`, joined to the loaded ones when they reach them. */
  const place = useCallback((messages: Message[], more: boolean, end: boolean) => {
    const known = now.current.loaded || [];
    if (end || messages.some((m) => known.some((it) => it.id === m.id))) {
      join(unique([...messages, ...known]), more);
      setApart(null);
    } else setApart({ messages, more });
  }, [join]);

  /**
   * Loads message `id` if it is not on screen, and opens what folds it away. Resolves with its
   * element, null when the chat no longer has it, or nothing when something else was shown meanwhile.
   */
  const show = useCallback(async (id: string): Promise<HTMLElement | null | undefined> => {
    const mine = ++turn.current;
    // Until it is in view the scroll position means nothing, so it must not read further messages in.
    busy.current = true;
    try {
      const has = (list?: Message[] | null) => Boolean(list?.some((m) => m.id === id));
      const { apart, loaded } = now.current;
      if (!has(apart ? apart.messages : loaded)) {
        if (has(loaded)) setApart(null);
        else {
          const page = await source.messagesAround?.(chatId, id, LEAD, CHAT_PAGE - LEAD) ?? [];
          if (mine !== turn.current) return undefined;
          const at = page.findIndex((m) => m.id === id);
          if (at < 0) return null;
          place(page, at >= LEAD, false);
        }
      }
      atBottom.current = false;
      setShown({ id });
      // Drawing the messages, then opening a fold around this one, takes a few frames.
      for (let frame = 0, ready = 0; frame < 90; frame++) {
        await new Promise((done) => { window.setTimeout(done, 16); });
        if (mine !== turn.current) return undefined;
        const el = scroller.current?.querySelector<HTMLElement>(`[data-event-id="${CSS.escape(id)}"]`);
        if (el && ++ready === 3) return el;
      }
      return null;
    } finally {
      if (mine === turn.current) busy.current = false;
    }
  }, [source, chatId, atBottom, scroller, place]);

  /** Reads on in one direction from messages shown apart. */
  const read = useCallback((older: boolean) => {
    const from = now.current.apart;
    if (!from || busy.current || (older && !from.more)) return;
    busy.current = true;
    const mine = turn.current;
    const page = older
      ? source.messages(chatId, from.messages[0].id)
      : source.messagesAround?.(chatId, from.messages.at(-1)!.id, 0, CHAT_PAGE) ?? Promise.resolve([]);
    page.then((read) => {
      const now_ = now.current.apart;
      if (mine !== turn.current || now_ !== from) return;
      if (older) {
        keepFrom.current = scroller.current?.scrollHeight ?? null;
        place(unique([...read, ...from.messages]), read.length >= CHAT_PAGE, false);
      } else place(unique([...from.messages, ...read]), from.more, read.length < CHAT_PAGE);
    }).catch(() => { if (mine === turn.current) onError(`Could not load ${older ? 'older' : 'newer'} messages. Scroll again to retry.`); })
      .finally(() => { if (mine === turn.current) busy.current = false; });
  }, [source, chatId, keepFrom, scroller, place, onError]);

  /** Back to the newest messages. */
  const leave = useCallback(() => {
    turn.current += 1;
    busy.current = false;
    held.current = false;
    atBottom.current = true;
    setShown(null);
    setApart(null);
    const el = scroller.current;
    if (el) el.scrollTop = el.scrollHeight;
  }, [atBottom, scroller]);

  /** Whether new messages at the end are followed from this scroll position. */
  const follows = useCallback((el: HTMLElement) => !held.current && !now.current.apart && el.scrollHeight - el.scrollTop - el.clientHeight < 80, []);
  /** While the find bar is open, news neither moves the view nor loses the place. */
  const hold = useCallback((on: boolean) => {
    held.current = on;
    if (scroller.current) atBottom.current = follows(scroller.current);
  }, [atBottom, scroller, follows]);

  return useMemo(() => ({ apart, shown, show, read, leave, follows, hold }), [apart, shown, show, read, leave, follows, hold]);
}

export type ChatWindow = ReturnType<typeof useChatWindow>;
