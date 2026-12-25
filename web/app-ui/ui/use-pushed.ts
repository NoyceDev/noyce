// What a notification said, in the open chat before the computer answers.
import { type RefObject, useEffect, useLayoutEffect, useRef } from 'react';
import { PUSHED_EVENT } from '../../lib/pushed';
import type { Message, Source } from '../data/source';

/** Adds a message that came with a notification while this chat was open or in the background. */
export function usePushed(source: Source, chatId: string, join: (add: (shown: Message[] | null) => Message[] | null) => void): void {
  const put = useRef(join);
  put.current = join;
  useEffect(() => {
    if (source.kind !== 'account') return undefined;
    let live = true;
    const look = () => {
      if (document.hidden) return;
      source.savedMessages?.(chatId).then((saved) => {
        const said = saved?.at(-1);
        if (!live || !said?.pushed) return;
        put.current((shown) => {
          const last = shown?.at(-1);
          // Its own copy is there, or the chat went on.
          return !shown || shown.some((m) => m.id === said.id) || (last && Date.parse(last.at) > Date.parse(said.at)) ? shown : [...shown, said];
        });
      }).catch(() => undefined);
    };
    document.addEventListener('visibilitychange', look);
    window.addEventListener('hashchange', look);
    window.addEventListener(PUSHED_EVENT, look);
    return () => { live = false; document.removeEventListener('visibilitychange', look); window.removeEventListener('hashchange', look); window.removeEventListener(PUSHED_EVENT, look); };
  }, [source, chatId]);
}

/**
 * When the whole message takes the place of its start, the person goes on reading where they are:
 * following the end of the chat would take the lines away from under their eyes. Call it before the
 * effect that follows the end.
 */
export function useKeepReading(scroller: RefObject<HTMLDivElement | null>, atBottom: RefObject<boolean>, messages: Message[] | null, follows: (el: HTMLDivElement) => boolean): void {
  const was = useRef<{ id: string; top: number } | null>(null);
  useLayoutEffect(() => {
    const el = scroller.current;
    const before = was.current;
    was.current = null;
    if (!el || !messages) return;
    const topOf = (id: string) => {
      const row = el.querySelector(`[data-event-id="${CSS.escape(id)}"]`);
      return row ? row.getBoundingClientRect().top - el.getBoundingClientRect().top + el.scrollTop : null;
    };
    const last = messages.at(-1);
    if (last?.cut) {
      const top = topOf(last.id);
      if (top !== null) was.current = { id: last.id, top };
    } else if (before && messages.some((m) => m.id === before.id && !m.cut)) {
      const top = topOf(before.id);
      if (top === null) return;
      el.scrollTop += top - before.top;
      atBottom.current = follows(el);
    }
  }, [messages, scroller, atBottom]); // eslint-disable-line react-hooks/exhaustive-deps
}
