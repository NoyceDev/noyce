// Messages written while the computer cannot be reached (data/outbox.ts): at the end of their chat,
// greyed like the ones that wait for the agent, and in one line above the chats when one of them
// needs the person and its chat is not open. A chat no longer shared has no other place to say so.
import { useEffect, useId, useRef, useState, type ReactNode } from 'react';
import type { Source } from '../data/source';
import type { Waiting } from '../data/outbox';
import { CopyButton } from '../ui/Copy';
import { when } from '../ui/format';
import { Icon } from '../ui/Icon';
import type { ShowNotice } from '../ui/live';
import { EditQueued } from './QueuedMessages';

type Outbox = NonNullable<Source['outbox']>;

/** Shows what waits now, and again when that or the link changes. */
function useOutbox(source: Source): Outbox | undefined {
  const [, again] = useState(0);
  const { outbox, connection } = source;
  useEffect(() => {
    const show = () => again((n) => n + 1);
    const off = [outbox?.onChange(show), connection?.onChange(show)];
    // The day a message may wait can end while the page is open.
    const timer = outbox && window.setInterval(show, 60000);
    return () => { off.forEach((stop) => stop?.()); window.clearInterval(timer); };
  }, [outbox, connection]);
  return outbox;
}

/** When the wait began, with the day when it was not today. */
function since(at: number): string {
  const start = new Date(at);
  if (start.toDateString() === new Date().toDateString()) return when(start.toISOString());
  return start.toLocaleString([], { month: 'short', day: 'numeric', hour: '2-digit', minute: '2-digit' });
}

/** What the person is asked, or null while the message only waits. */
function asks(outbox: Outbox, source: Source, it: Waiting): { why: string; send: string } | null {
  if (it.refused) return { why: it.refused.code === 'not_shared' ? 'This chat is no longer shared with this device, so the message was not sent.' : it.refused.message, send: 'Send again' };
  // Whether to send it is a question for when it can be sent.
  if (source.connection?.state !== 'ready') return null;
  const needs = outbox.needs(it);
  if (needs === 'old') return { why: `Waiting since ${since(it.at)}. Still send it?`, send: 'Send' };
  if (needs === 'update') return { why: 'The Noyce on this computer cannot tell Jake that a message waited, so it was not sent. Update Noyce there, or copy your words.', send: '' };
  if (needs === 'unsure') return { why: 'It may have arrived. Look in the chat before you send it again.', send: 'Send again' };
  return null;
}

export function WaitingMessages({ source, chats, bubble, onSent, onToast }: { source: Source; /** The ids this chat goes by. */ chats: (string | undefined)[]; /** Draws a message as the chat does. */ bubble: (text: string) => ReactNode; /** One went out: `queued` when it now waits for the agent. */ onSent: (id: string, text: string, queued: boolean) => void; onToast: ShowNotice }) {
  const outbox = useOutbox(source);
  const [problem, setProblem] = useState('');
  const here = useRef(chats);
  here.current = chats;
  const sent = useRef(onSent);
  sent.current = onSent;
  useEffect(() => {
    const out = (event: Event) => {
      const { chat, id, text, status } = (event as CustomEvent<{ chat: string; id: string; text: string; status?: unknown }>).detail;
      if (here.current.includes(chat)) sent.current(id, text, status === 'queued');
    };
    window.addEventListener('noyce:outbox-sent', out);
    return () => window.removeEventListener('noyce:outbox-sent', out);
  }, []);
  const items = outbox?.items.filter((it) => chats.includes(it.chatId)) ?? [];
  if (!outbox || !items.length) return null;
  const save = (it: Waiting, text: string) => {
    setProblem('');
    void outbox.agree(it.id, text).then((kept) => {
      if (kept) outbox.hold(null);
      else setProblem('This message has already been sent, so it could not be changed. Copy your words to send them as a new message.');
    }, () => setProblem('The change could not be saved on this device. Try again.'));
  };
  const remove = (it: Waiting) => void outbox.remove(it.id).then(
    () => onToast('Message removed.', { label: 'Undo', run: () => void outbox.restore(it).catch(() => onToast('The message could not be put back.')) }),
    () => setProblem('The message could not be removed. Try again.'),
  );
  return (
    <div className="queued-list" role="group" aria-label="Messages waiting for your computer">
      <div className="queued-head"><span role="status">{items.length === 1 ? 'Waits on this device for your computer' : `${items.length} messages wait on this device for your computer`}</span></div>
      {items.map((it) => {
        if (outbox.editing === it.id) return <EditQueued key={it.id} q={{ id: it.id, text: it.text, due_at: 0, status: 'pending' }} timed={false} onCancel={() => { setProblem(''); outbox.hold(null); }} onSave={(text) => save(it, text)} />;
        const ask = asks(outbox, source, it);
        const going = outbox.sending === it.id;
        return (
          <div key={it.id} className="bubble-wrap queued" data-open data-delivering={going || undefined}>
            <div className="queued-text">{bubble(it.text)}</div>
            {ask && <p className="queued-note" role="status">{ask.why}</p>}
            <div className="queued-foot">
              {!going && <div className="queued-actions" role="group" aria-label="Waiting message actions">
                <button type="button" className="icon-btn danger" aria-label={`Remove message: ${it.text.slice(0, 60)}`} title="Remove" onClick={() => remove(it)}><Icon name="trash" size={15} /></button>
                <button type="button" className="icon-btn" aria-label={`Edit message: ${it.text.slice(0, 60)}`} title="Edit" onClick={() => outbox.hold(it.id)}><Icon name="pencil" size={15} /></button>
                {ask?.send && <button type="button" className="btn ghost sm" onClick={() => void outbox.agree(it.id)}>{ask.send}</button>}
              </div>}
              <span className="queued-when" key={going ? 'sending' : 'waiting'}><Icon name="clock" size={13} />{going ? 'Sending' : `Waiting since ${since(it.at)}`}</span>
            </div>
          </div>
        );
      })}
      {problem && <p className="queued-note" role="alert">{problem}</p>}
    </div>
  );
}

/** The waiting messages that need the person, for chats that are not open. */
export function WaitingBar({ source, open, listed, onOpen }: { source: Source; /** The chat on screen. */ open: string | null; /** Whether a chat can be opened. */ listed: (id: string) => boolean; onOpen: (id: string) => void }) {
  const id = useId();
  const outbox = useOutbox(source);
  const [shown, setShown] = useState(false);
  const items = outbox?.items.filter((it) => it.chatId !== open) ?? [];
  const asked = items.flatMap((it) => { const ask = outbox && asks(outbox, source, it); return ask ? [{ it, ask }] : []; });
  if (!outbox || !asked.length) return null;
  return (
    <section className="reopen-bar" aria-label="Messages that were not sent">
      <div className="reopen-line">
        <span className="grow" role="status">{asked.length === 1 ? 'A message was not sent. It needs your answer.' : `${asked.length} messages were not sent. They need your answer.`}</span>
        <button type="button" className="btn sm outline" aria-expanded={shown} aria-controls={id} onClick={() => setShown((v) => !v)}>{shown ? 'Hide' : 'Show'}</button>
      </div>
      {shown && (
        <ul id={id} className="reopen-list">
          {asked.map(({ it, ask }) => (
            <li key={it.id} className="waiting-item">
              <p className="reopen-stuck"><b>{it.title || 'Chat'}</b> <span>{ask.why}</span></p>
              <p className="waiting-words">{it.text}</p>
              <div className="reopen-line">
                {listed(it.chatId) && <button type="button" className="btn sm outline" onClick={() => onOpen(it.chatId)}>Open chat</button>}
                {ask.send && <button type="button" className="btn sm outline" onClick={() => void outbox.agree(it.id)}>{ask.send}</button>}
                <CopyButton text={it.text} />
                <button type="button" className="icon-btn danger" aria-label={`Remove message: ${it.text.slice(0, 60)}`} title="Remove" onClick={() => void outbox.remove(it.id)}><Icon name="trash" size={15} /></button>
              </div>
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}
