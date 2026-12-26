// The find bar of one chat: Ctrl+F (Cmd+F on a Mac, unless changed) or the chat's menu opens it. The computer
// searches the whole conversation; the hits in what is on screen are marked with the browser's own
// highlights, so the messages themselves are never changed.
import { type RefObject, useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react';
import type { Chat, Message, Source } from '../data/source';
import type { ChatWindow } from './chat-window';
import { APART, findHere, firstHit, foldQuery, type Found, type Hit, keptHit, notKept, numberOf, places, step } from './find-in-chat';
import { Icon } from './Icon';
import { replyHtml } from './ReplyMarkdown';
import { keyLabel, keysOf, shortcutFor } from './shortcuts';
import { splitSideContext } from './side-chat';
import { splitAttachmentsText } from '../shell/sources';

const OPEN = 'noyce:find-in-chat';
/** Opens the find bar of the chat `id`, wherever it is shown. */
export function openFind(id: string) { window.dispatchEvent(new CustomEvent(OPEN, { detail: id })); }
/** Runs `then` when the find bar of a chat is asked for. */
export function onOpenFind(then: (id: string) => void): () => void {
  const hear = (event: Event) => then((event as CustomEvent<string>).detail);
  window.addEventListener(OPEN, hear);
  return () => window.removeEventListener(OPEN, hear);
}


/** Typing settles this long before the chat is searched. */
const TYPING_MS = 150;

/** The keys that open the find bar, as this system names them; empty when it has none. */
export const findShortcut = (): string => { const keys = keysOf('find'); return keys ? keyLabel(keys) : ''; };

// The pane last used, for a shortcut pressed while nothing in a pane has the focus.
let lastPane = 'chat';
const paneOf = (el: EventTarget | null) => (el instanceof Element ? el.closest<HTMLElement>('[data-pane]')?.dataset.pane : undefined);
if (typeof document !== 'undefined') {
  for (const type of ['pointerdown', 'focusin']) document.addEventListener(type, (e) => { lastPane = paneOf(e.target) ?? lastPane; }, true);
}

/** The parts of a message that hold its words; pictures, buttons and times are not searched. */
function wordsOf(el: HTMLElement): HTMLElement[] {
  return el.matches('li') ? [el] : [...el.querySelectorAll<HTMLElement>(':scope > .bubble, .attach-chip > .ellipsis, :scope > .md')];
}

const BLOCK = 'p, li, h1, h2, h3, h4, h5, h6, td, th, pre, blockquote, div, b';

/** The text drawn in `roots`, piece by piece; a piece without a node keeps two blocks apart. */
function drawnText(roots: ParentNode[]): { pieces: string[]; nodes: (Text | null)[] } {
  const pieces: string[] = [];
  const nodes: (Text | null)[] = [];
  let block: Element | null | undefined;
  for (const root of roots) {
    const walk = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
    for (let node = walk.nextNode() as Text | null; node; node = walk.nextNode() as Text | null) {
      // What is drawn from a formula or diagram is not the reply's words; its source is.
      const inside = node.parentElement?.closest('.snippet-bar, [data-drawn]') ? undefined : node.parentElement?.closest(BLOCK) ?? null;
      if (inside === undefined) continue;
      if (block !== undefined && inside !== block) { pieces.push(APART); nodes.push(null); }
      block = inside;
      pieces.push(node.data);
      nodes.push(node);
    }
  }
  return { pieces, nodes };
}

function rangesIn(el: HTMLElement, query: string): Range[] {
  const { pieces, nodes } = drawnText(wordsOf(el));
  return places(pieces, query).flatMap(({ from, to }) => {
    const start = nodes[from.piece], end = nodes[to.piece];
    if (!start || !end) return [];
    const range = document.createRange();
    range.setStart(start, from.at);
    range.setEnd(end, to.at);
    const hidden = start.parentElement?.closest('.drawn > .rich-src');
    if (hidden) range.selectNode(hidden.parentElement!);
    return [range];
  });
}

/** What a loaded message shows, for a search on this device. */
function piecesOf(m: Message): string[] {
  if (m.role === 'tool') return m.tool === 'image' ? [] : [m.tool || 'Tool', APART, m.text.trim()];
  if (m.role === 'system') return [];
  if (m.role === 'user') {
    const { body, files } = splitAttachmentsText(splitSideContext(m.text)?.text ?? m.text);
    return [body.replace(/(?:\n?\[Image(?::[^\n]*)?\]\s*)+$/, ''), ...files.flatMap((path) => [APART, path.split(/[\\/]/).pop() ?? ''])];
  }
  const drawn = document.createElement('template');
  drawn.innerHTML = replyHtml(m.text);
  return drawnText([drawn.content]).pieces;
}

// One highlight of each kind serves every open bar; each bar adds and takes away its own ranges.
const marks = typeof Highlight === 'function' && typeof CSS !== 'undefined' && CSS.highlights
  ? { all: new Highlight(), now: new Highlight() }
  : null;
if (marks) {
  marks.now.priority = 1;
  CSS.highlights.set('find-hit', marks.all);
  CSS.highlights.set('find-now', marks.now);
}

/** Scrolls every box around the words (a code block, a table, the chat) until they can be seen. */
function bringIntoView(range: Range, chat: HTMLElement) {
  for (let box = range.startContainer.parentElement; box; box = box.parentElement) {
    const at = range.getBoundingClientRect();
    const frame = box.getBoundingClientRect();
    if (box === chat) {
      const margin = Math.min(96, frame.height / 4);
      if (at.top < frame.top + margin || at.bottom > frame.bottom - margin) box.scrollTop += (at.top + at.bottom) / 2 - (frame.top + frame.bottom) / 2;
      return;
    }
    if (box.scrollWidth > box.clientWidth && (at.left < frame.left || at.right > frame.right)) box.scrollLeft += (at.left + at.right) / 2 - (frame.left + frame.right) / 2;
    if (box.scrollHeight > box.clientHeight && (at.top < frame.top || at.bottom > frame.bottom)) box.scrollTop += (at.top + at.bottom) / 2 - (frame.top + frame.bottom) / 2;
  }
}

/** Shows a message in the middle of the chat and rings it for a moment. */
export function ringMessage(el: HTMLElement) {
  el.scrollIntoView({ block: 'center' });
  el.classList.add('msg-focus');
  window.setTimeout(() => el.classList.remove('msg-focus'), 2200);
}

export function FindInChat({ source, chat, win, loaded, scroller, offline }: {
  source: Source;
  chat: Chat;
  win: ChatWindow;
  /** The messages loaded here, searched while the computer cannot be asked. */
  loaded: Message[] | null;
  scroller: RefObject<HTMLDivElement | null>;
  offline: boolean;
}) {
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState('');
  const [found, setFound] = useState<Found | null>(null);
  const [hit, setHit] = useState<Hit | null>(null);
  const [problem, setProblem] = useState('');
  // Only what is on this device was searched: why the count is not of the whole chat.
  const [partly, setPartly] = useState('');
  const bar = useRef<HTMLDivElement>(null);
  const input = useRef<HTMLInputElement>(null);
  const before = useRef<HTMLElement | null>(null);
  const asked = useRef(0);
  const now = useRef({ found, hit, loaded, query });
  now.current = { found, hit, loaded, query };

  const close = useCallback(() => {
    asked.current += 1;
    setOpen(false);
    setFound(null);
    setHit(null);
    const back = before.current;
    // The menu that opened the bar may be gone: then the message box takes the focus.
    const visible = back?.isConnected && back !== document.body && back.offsetParent !== null;
    (visible ? back : scroller.current?.parentElement?.querySelector<HTMLElement>('textarea'))?.focus({ preventScroll: true });
  }, [scroller]);

  const start = useCallback(() => {
    if (!bar.current) before.current = document.activeElement as HTMLElement | null;
    setOpen(true);
    const take = () => { input.current?.select(); input.current?.focus(); };
    take();
    // A chat that another pane covered takes the focus only once it is drawn again.
    window.setTimeout(() => { if (input.current && document.activeElement !== input.current) take(); }, 50);
  }, []);
  useEffect(() => onOpenFind((id) => { if (id === chat.id || id === chat.hostedId) start(); }), [chat.id, chat.hostedId, start]);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.defaultPrevented || !shortcutFor(e, ['find'])) return;
      // Only the chat in the pane being used answers; other panes keep their own find.
      const mine = scroller.current;
      if (!mine?.offsetParent || paneOf(mine) !== (paneOf(document.activeElement) ?? lastPane)) return;
      if (document.querySelector('[role="dialog"][aria-modal="true"]')) return;
      e.preventDefault();
      start();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [scroller, start]);

  // The bar takes its room from the top of the chat: what is being read stays where it is.
  const { hold } = win;
  useLayoutEffect(() => {
    if (!open) return undefined;
    const el = scroller.current;
    const height = bar.current?.offsetHeight ?? 0;
    if (el) el.scrollTop += height;
    hold(true);
    input.current?.focus();
    return () => { if (el) el.scrollTop -= height; hold(false); };
  }, [open, hold, scroller]);

  /** The message at the top of what is on screen. */
  const reading = useCallback((): string | null => {
    const el = scroller.current;
    if (!el) return null;
    const top = el.getBoundingClientRect().top;
    const seen = [...el.querySelectorAll<HTMLElement>('[data-event-id]')].find((it) => it.getBoundingClientRect().bottom > top + 40);
    return seen?.dataset.eventId ?? null;
  }, [scroller]);

  const { show } = win;
  const goTo = useCallback(async (next: Hit) => {
    setHit(next);
    const words = now.current.query;
    const el = await show(next.id).catch(() => null);
    const chatBox = scroller.current;
    if (now.current.hit !== next || !chatBox) return;
    if (el === undefined) return;
    if (!el) { setProblem('Could not show this message. It may have been removed, or your computer did not answer.'); return; }
    const ranges = rangesIn(el, words);
    if (ranges.length) bringIntoView(ranges[Math.min(next.nth, ranges.length - 1)], chatBox);
    else ringMessage(el);
  }, [show, scroller]);

  /** Searches the chat. Null when a newer search took over or it failed; the bar then says why. */
  const search = useCallback(async (words: string, near: string | null): Promise<Found | null> => {
    const mine = ++asked.current;
    let why = offline ? 'Only the messages saved on this device are searched. Connect to your computer to search the whole chat.' : '';
    let answer: Found | null = null;
    let failed = '';
    if (!offline && !source.demo) {
      try {
        answer = await source.command({ type: 'chat_find', session_id: chat.id, query: words, near }, 'chat_find') as unknown as Found;
      } catch (e) {
        const said = e instanceof Error ? e.message : '';
        if (/unsupported|unknown/i.test(said)) why = 'Only the messages loaded here are searched. Update Noyce on your computer to search the whole chat.';
        else failed = said || 'Could not search this chat. Try again.';
      }
    }
    if (mine !== asked.current) return null;
    if (!answer && !failed) answer = findHere((now.current.loaded || []).map((m) => ({ id: m.id, pieces: piecesOf(m) })), words, near);
    setPartly(why);
    setProblem(failed);
    setFound(answer);
    return answer;
  }, [source, chat.id, offline]);

  // Typing: look once it settles, from the hit shown or else from what is being read.
  const wanted = open ? foldQuery(query) : '';
  useEffect(() => {
    if (!wanted) { asked.current += 1; setFound(null); setHit(null); setProblem(''); setPartly(''); return undefined; }
    const timer = window.setTimeout(() => {
      void search(query, now.current.hit?.id ?? reading()).then((answer) => {
        if (!answer) return;
        const first = firstHit(answer);
        if (first) void goTo(first); else setHit(null);
      });
    }, TYPING_MS);
    return () => window.clearTimeout(timer);
    // `query` differs from `wanted` only in case and spaces, which find the same.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [wanted, search, goTo, reading]);

  // News: count again and keep the hit, without moving the view.
  const last = loaded?.at(-1);
  const news = `${loaded?.length ?? 0}:${last?.id ?? ''}:${last?.text.length ?? 0}`;
  const newsSeen = useRef(news);
  const again = useCallback(() => {
    const { query, hit, found } = now.current;
    if (!found) return;
    void search(query, hit?.id ?? null).then((answer) => { if (answer) setHit(hit ? keptHit(answer, hit) : null); });
  }, [search]);
  useEffect(() => {
    if (newsSeen.current === news) return undefined;
    newsSeen.current = news;
    const timer = window.setTimeout(again, 400);
    return () => window.clearTimeout(timer);
  }, [news, again]);
  const older = Boolean(found?.reading);
  useEffect(() => {
    if (!older) return undefined;
    const timer = window.setInterval(again, 5000);
    return () => window.clearInterval(timer);
  }, [older, again]);

  const move = async (by: 1 | -1) => {
    let list = found;
    if (!list?.total) return;
    if (!hit) { const first = firstHit(list); if (first) await goTo(first); return; }
    let next = step(list, hit, by);
    if (typeof next === 'string') {
      const whole = list.skipped === 0 && list.messages.reduce((sum, [, count]) => sum + count, 0) === list.total;
      if (next === 'on') {
        list = await search(query, hit.id);
        if (!list) return;
        next = step(list, keptHit(list, hit!) ?? hit!, by);
      } else if (!whole) {
        // From the other end: the start of the chat, or its end when no message is named.
        list = await search(query, next === 'start' ? 'start' : null);
        if (!list) return;
      }
      if (typeof next === 'string') {
        const [id, count] = (next === 'start' ? list.messages[0] : list.messages.at(-1)) ?? [];
        if (!id || !count) return;
        next = { id, nth: next === 'start' ? 0 : count - 1 };
      }
    }
    await goTo(next);
  };

  // Marks the hits on screen, and again whenever messages arrive or something is opened.
  useEffect(() => {
    const column = scroller.current?.querySelector('.chat-column');
    if (!wanted || !column || !marks) return undefined;
    let mine: { all: Range[]; now: Range[] } = { all: [], now: [] };
    const clear = () => { mine.all.forEach((it) => marks.all.delete(it)); mine.now.forEach((it) => marks.now.delete(it)); };
    const paint = () => {
      timer = 0;
      clear();
      mine = { all: [], now: [] };
      for (const el of column.querySelectorAll<HTMLElement>('[data-event-id]')) {
        const ranges = rangesIn(el, wanted);
        if (hit && el.dataset.eventId === hit.id && ranges.length) mine.now = ranges.splice(Math.min(hit.nth, ranges.length - 1), 1);
        mine.all.push(...ranges);
      }
      mine.all.forEach((it) => marks.all.add(it));
      mine.now.forEach((it) => marks.now.add(it));
    };
    let timer = 0;
    const later = () => { if (!timer) timer = window.setTimeout(paint, 60); };
    paint();
    const watch = new MutationObserver(later);
    watch.observe(column, { childList: true, subtree: true, characterData: true });
    return () => { watch.disconnect(); window.clearTimeout(timer); clear(); };
  }, [wanted, hit, scroller]);

  if (!open) return null;
  const number = found ? numberOf(found, hit) : null;
  const none = found?.total === 0;
  const count = !found ? '' : none ? 'No results' : number ? `${number.toLocaleString()} of ${found.total.toLocaleString()}` : `${found.total.toLocaleString()} ${found.total === 1 ? 'result' : 'results'}`;
  const note = problem || partly
    || (older ? 'Older messages are still being read in, so there may be more.' : '')
    || (found ? notKept(chat.agent) : '');
  return (
    <div ref={bar} className="find-bar" role="search" aria-label="Find in this chat"
      onKeyDown={(e) => { if (e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); close(); } }}>
      <div className="find-row">
        <input ref={input} type="text" className="find-text" aria-label="Find in this chat" placeholder="Find in this chat" autoComplete="off" spellCheck={false} enterKeyHint="search" maxLength={200} value={query}
          onChange={(e) => setQuery(e.target.value)}
          onKeyDown={(e) => { if (e.key === 'Enter' && !e.nativeEvent.isComposing) { e.preventDefault(); void move(e.shiftKey ? -1 : 1); } }} />
        <span className="find-count" role="status">{count}</span>
        <button type="button" className="icon-btn" aria-label="Previous result" title="Previous (Shift+Enter)" disabled={!found?.total} onClick={() => void move(-1)}><Icon name="chevronUp" size={16} /></button>
        <button type="button" className="icon-btn" aria-label="Next result" title="Next (Enter)" disabled={!found?.total} onClick={() => void move(1)}><Icon name="chevronDown" size={16} /></button>
        <button type="button" className="icon-btn" aria-label="Close find" title="Close (Esc)" onClick={close}><Icon name="close" size={16} /></button>
      </div>
      {note && <p className="find-note" role={problem ? 'alert' : 'status'}>{note}</p>}
    </div>
  );
}
