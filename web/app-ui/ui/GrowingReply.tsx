// The reply an agent is writing, below the finished messages. It has its own state, so the chat is
// not drawn again when it grows. The finished message from the agent's log takes its place.
import { type RefObject, useEffect, useLayoutEffect, useRef, useState } from 'react';
import { type Growing, isFinished, nextGrowing, type Written } from '../data/growing-reply';
import type { Chat, Message, Source } from '../data/source';
import { CopyButton } from './Copy';
import { ReplyMarkdown } from './ReplyMarkdown';

/** How long text stays that is finished or given up, while its message is on the way. */
const STAY_MS = 3000;
/** A browser opens six connections to one address: only this many chats wait on the computer for news. */
const MAX_WAITING = 2;
let waiting = 0;

export function GrowingReply({ source, chat, messages, active, scroller, following }: {
  source: Source;
  chat: Pick<Chat, 'id' | 'hostedId' | 'agent'>;
  messages: Message[];
  /** The agent works. */
  active: boolean;
  scroller: RefObject<HTMLElement | null>;
  /** The reader is at the end of the chat. */
  following: RefObject<boolean>;
}) {
  const [shown, setShown] = useState<Growing | null>(null);
  const element = useRef<HTMLDivElement>(null);
  const id = chat.hostedId || chat.id;

  useEffect(() => {
    if (!active) {
      const gone = window.setTimeout(() => setShown(null), STAY_MS);
      return () => window.clearTimeout(gone);
    }
    let stopped = false;
    let timer = 0;
    let leaving = 0;
    let after = 0;
    let text = '';
    const show = (answer: Written) => {
      if (answer.text !== null) text = answer.text;
      // Text someone is selecting stays as it is; the next answer brings the rest.
      const selection = window.getSelection();
      if (selection && !selection.isCollapsed && element.current?.contains(selection.anchorNode)) return;
      setShown((now) => nextGrowing(now, answer, text));
      const leave = Boolean(answer.stored) || !text;
      if (leave && !leaving) leaving = window.setTimeout(() => setShown(null), STAY_MS);
      if (!leave) { window.clearTimeout(leaving); leaving = 0; }
    };
    // One question at a time: a slow link gets the newest text, never a line of old ones.
    const ask = async () => {
      // Nobody looks: the computer is not asked, and the agent's hook falls silent.
      if (document.hidden) { timer = window.setTimeout(() => void ask(), 1000); return; }
      const wait = waiting < MAX_WAITING;
      if (wait) waiting += 1;
      let pause = 0;
      try {
        const answer = await source.command({ type: 'message_being_written', session_id: id, after, wait }, 'writing', 15000) as unknown as Written;
        if (stopped) return;
        if (answer.hosted) {
          after = answer.at;
          show(answer);
          if (!wait) pause = 800;
        } else pause = 3000;
      } catch {
        // An older Noyce, or no connection: the finished message shows as it always did.
        pause = 10000;
      } finally {
        if (wait) waiting -= 1;
      }
      if (!stopped) timer = window.setTimeout(() => void ask(), pause);
    };
    void ask();
    return () => { stopped = true; window.clearTimeout(timer); window.clearTimeout(leaving); };
  }, [source, id, active]);

  const visible = shown !== null && !isFinished(shown, messages, chat.agent === 'codex');
  // Follows the end only for a reader who is there. The mark keeps the finished reply from fading in.
  useLayoutEffect(() => {
    const el = scroller.current;
    if (!el || !visible) return;
    el.dataset.grew = '';
    if (following.current) el.scrollTop = el.scrollHeight;
  }, [visible, shown, scroller, following]);

  if (!visible) return null;
  return (
    <div className="reply growing" ref={element} aria-busy="true">
      <ReplyMarkdown text={shown.text} />
      {/* Holds the place of the finished reply's buttons, so nothing below moves. */}
      <div className="reply-meta" aria-hidden="true"><CopyButton text="" /></div>
    </div>
  );
}
