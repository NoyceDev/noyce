// The messages that wait for the agent, at the end of the chat as greyed bubbles of yours. One
// that is sent takes its place in the conversation.
import { useCallback, useEffect, useRef, useState, type ReactNode } from 'react';
import { notInChatYet } from '../data/chat-tail';
import type { Chat, Message, Source } from '../data/source';
import { localInput } from '../ui/chat-place';
import { useBusy } from '../ui/busy';
import { when } from '../ui/format';
import { Icon } from '../ui/Icon';
import type { ShowNotice } from '../ui/live';
import { normalizeNativeQueue, type NativeQueueItem, sendAllQueued, sendNowLabel, sendNowReceipt } from '../ui/queue';
import { LoadError } from '../ui/Skeleton';

type Queued = { id: string; text: string; due_at: number; status: string };

const waits = (q: Queued) => ['pending', 'queued', 'delivering'].includes(q.status);
/** Its delivery was not confirmed: it keeps its text until the person sends it again or dismisses it. */
const unsure = (q: Queued) => q.status === 'uncertain' || q.status === 'failed';
/** Waiting for a set time, rather than for the agent to be free. */
const scheduledLater = (q: Queued) => q.due_at * 1000 > Date.now() + 60000;

export function QueuedMessages({ source, chat, saved, lastYours, newest, bubble, onSent, onTaken, onToast }: { source: Source; chat: Chat; /** What the agent has in the chat. */ saved: Message[]; /** Your newest message in the chat: a new one may be one that waited. */ lastYours?: string; /** The newest message shown: one that waits comes after it. */ newest: string | null; /** Draws a message as the chat does. */ bubble: (text: string) => ReactNode; /** One left the queue for the agent. */ onSent: (text: string, seen: { last: string | null; at: number }) => void; /** The agent took one out of its own queue: the chat has it. */ onTaken: () => void; onToast: ShowNotice }) {
  const [items, setItems] = useState<Queued[]>([]);
  const [native, setNative] = useState<NativeQueueItem[]>([]);
  const [mode, setMode] = useState(chat.sendNowMode);
  const [failed, setFailed] = useState(false);
  const [editing, setEditing] = useState<string | null>(null);
  const [tapped, setTapped] = useState<string | null>(null);
  const [sendingAll, setSendingAll] = useState(false);
  const queueAction = useBusy();
  const queueBusy = queueAction.busy();
  const [problem, setProblem] = useState('');
  const [note, setNote] = useState('');
  // The message whose Send now found the agent busy with no way to add it without stopping.
  const [offer, setOffer] = useState<string | null>(null);
  // Stop held the queue: nothing goes out until the person writes again or sends a message.
  const [held, setHeld] = useState(false);
  const box = useRef<HTMLDivElement>(null);
  const reading = useRef<{ again: boolean } | null>(null);
  // What the chat ended with, and when, as each message was first seen waiting: the agent's copy comes after that.
  const seen = useRef(new Map<string, { last: string | null; at: number }>());
  const newestNow = useRef(newest);
  newestNow.current = newest;
  const shown = useRef<Queued[]>([]);
  shown.current = items;
  const agentHeld = useRef<NativeQueueItem[]>([]);
  const sent = useRef(onSent);
  sent.current = onSent;
  const taken = useRef(onTaken);
  taken.current = onTaken;

  const began = (id: string) => { if (!seen.current.has(id)) seen.current.set(id, { last: newestNow.current, at: Date.now() }); };
  const loadAgain = useRef<() => unknown>(() => undefined);
  const load = useCallback(() => {
    if (source.connection && source.connection.state !== 'ready') return Promise.resolve();
    // One read at a time. What changed meanwhile makes its answer old, and it is asked once more.
    if (reading.current) { reading.current.again = true; return Promise.resolve(); }
    const read = { again: false };
    reading.current = read;
    return source.command({ type: 'schedules', session_id: chat.id }, 'schedules').then((r) => {
      if (reading.current !== read || read.again) return;
      // The desktop lists the newest first.
      const all = ((r.messages as Queued[]) || []).slice().reverse();
      const inAgent = normalizeNativeQueue(r.native_queue);
      const holds = (id: string) => inAgent.some((it) => it.id === id);
      // Typed into the agent's own queue it is delivered, but it still waits: not in the chat yet.
      for (const was of shown.current) if (waits(was) && !holds(was.id) && all.some((it) => it.id === was.id && it.status === 'delivered')) {
        sent.current(was.text, seen.current.get(was.id) ?? { last: newestNow.current, at: Date.now() });
      }
      if (agentHeld.current.some((was) => !holds(was.id))) taken.current();
      agentHeld.current = inAgent;
      for (const it of all) if (waits(it)) began(it.id);
      setItems(all.filter((it) => waits(it) || (unsure(it) && it.text)));
      setHeld(r.held_after_stop === true);
      setMode(typeof r.send_now_mode === 'string' ? r.send_now_mode : chat.sendNowMode);
      setNative(inAgent);
      setFailed(false);
    }).catch(() => { if (reading.current === read) setFailed(true); }).finally(() => {
      if (reading.current !== read) return;
      reading.current = null;
      if (read.again) void loadAgain.current();
    });
  }, [source, chat.id, chat.sendNowMode]);

  loadAgain.current = load;
  useEffect(() => () => { reading.current = null; }, [load]);
  useEffect(() => { void load(); }, [load, chat.queuedCount, lastYours]);
  // Only a chat with something waiting is asked again and again.
  const some = items.length + native.length > 0 || Boolean(chat.queuedCount);
  useEffect(() => {
    if (!some) return;
    // Not on top of a read that is under way: over a slow link no answer would ever count, and a
    // message that went out would stay here as queued.
    const timer = window.setInterval(() => { if (!reading.current) void load(); }, 5000);
    return () => window.clearInterval(timer);
  }, [some, load]);
  useEffect(() => {
    const offered = (event: Event) => { const id = (event as CustomEvent<unknown>).detail; if (typeof id === 'string') setOffer(id); };
    // A message that was just queued is there at once, not after the desktop was asked.
    const changed = (event: Event) => {
      const added = (event as CustomEvent<{ chat: string; id: string; text: string; due_at?: number } | null>).detail;
      if (added?.chat === chat.id) began(added.id);
      if (added?.chat === chat.id) setItems((list) => (list.some((it) => it.id === added.id) ? list : [...list, { id: added.id, text: added.text, due_at: added.due_at ?? 0, status: 'pending' }]));
      void load();
    };
    window.addEventListener('noyce:queue-interrupt-offer', offered);
    window.addEventListener('noyce:queue-changed', changed);
    return () => { window.removeEventListener('noyce:queue-interrupt-offer', offered); window.removeEventListener('noyce:queue-changed', changed); };
  }, [load, chat.id]);
  useEffect(() => {
    if (!tapped) return;
    const away = (e: PointerEvent) => { if (!box.current?.contains(e.target as Node)) setTapped(null); };
    document.addEventListener('pointerdown', away);
    return () => document.removeEventListener('pointerdown', away);
  }, [tapped]);

  const run = (type: string, id: string, more: Record<string, unknown> = {}, done?: () => void) => {
    setProblem('');
    setNote('');
    void queueAction.run('queue', () => source.command({ type, session_id: chat.id, id, ...more }, `${type}_ack`).then((r) => {
      setEditing(null);
      setTapped(null);
      done?.();
      if (type === 'send_now') {
        const receipt = sendNowReceipt(r);
        // What did not go through yet stays next to the button that answers it.
        if (receipt.needsInterrupt || receipt.uncertain) setNote(receipt.text); else onToast(receipt.text);
        setOffer(receipt.needsInterrupt ? id : null);
      } else if (type === 'cancel_schedule' || type === 'dismiss_message') {
        setItems((list) => list.filter((it) => it.id !== id));
      }
      return load();
    }).catch((e: Error) => setProblem(
      // A computer on an older Noyce does not know Send now yet.
      type === 'send_now' && /unsupported/i.test(e.message) ? 'Update Noyce on your computer to use Send now.' : e.message,
    )));
  };
  // Undo only for a message that can be put back whole: its secrets kept, and one the queue takes.
  const whole = (q: Queued) => !q.text.includes('[REDACTED') && !q.text.startsWith('/') && q.text.length <= 4000;
  const putBack = (q: Queued) => {
    run('schedule', crypto.randomUUID(), { text: q.text, due_at: Math.max(q.due_at, Math.floor(Date.now() / 1000) + 5) });
  };
  const remove = (q: Queued) => run('cancel_schedule', q.id, {}, () => onToast('Message removed.', whole(q) ? { label: 'Undo', run: () => putBack(q) } : undefined));
  const sendAll = () => {
    void queueAction.run('queue', async () => {
      setProblem('');
      setNote('');
      setSendingAll(true);
      await sendAllQueued((req, reply) => source.command(req, reply), chat.id)
        .then((result) => { setNote(result.text); return load(); })
        .catch((e: Error) => setProblem(e.message))
        .finally(() => setSendingAll(false));
    });
  };

  // One whose delivery is not confirmed stays: the person is asked about it.
  const listed = new Set(notInChatYet(items.filter((it) => waits(it) && !scheduledLater(it)), saved, seen.current));
  const shownItems = items.filter((it) => !waits(it) || scheduledLater(it) || listed.has(it));
  const waiting = shownItems.filter(waits).length;
  const sendNow = sendNowLabel(mode);
  if (!shownItems.length && !native.length && !(some && failed) && !note && !problem) return null;
  return (
    <div ref={box} className="queued-list" role="group" aria-label="Queued messages" aria-busy={queueBusy || undefined}>
      {failed && <LoadError what="queued messages" reason="the desktop did not answer" onRetry={load} compact />}
      {(waiting > 1 || (held && waiting > 0)) && (
        <div className="queued-head">
          <span role="status">{held ? 'Paused because you pressed Stop. Send a message to continue.' : `${waiting} messages wait`}</span>
          {waiting > 1 && <button type="button" className="btn ghost sm" disabled={queueBusy} title="Send every queued message in order, one per turn, without stopping work" onClick={sendAll}>{sendingAll ? 'Sending...' : 'Send all'}</button>}
        </div>
      )}
      {native.map((q) => (
        <div key={q.id} className="bubble-wrap queued">
          {bubble(q.text)}
          <div className="queued-foot"><span className="queued-when"><Icon name="terminal" size={13} />In the agent’s own queue</span></div>
        </div>
      ))}
      {shownItems.map((q) => {
        const timed = scheduledLater(q);
        if (editing === q.id) return <EditQueued key={q.id} q={q} timed={timed} busy={queueBusy} onCancel={() => setEditing(null)} onSave={(text, due_at) => run('update_schedule', q.id, { text, ...(due_at ? { due_at } : {}) })} />;
        return (
          <div key={q.id} className="bubble-wrap queued" data-delivering={q.status === 'delivering' || undefined}
            data-open={tapped === q.id || offer === q.id || unsure(q) || undefined}>
            <div className="queued-text" onClick={(e) => { if (!(e.target as HTMLElement).closest('button, a')) setTapped((id) => (id === q.id ? null : q.id)); }}>{bubble(q.text)}</div>
            <div className="queued-foot">
              {unsure(q) ? (
                <div className="queued-actions" role="group" aria-label="Unconfirmed message actions">
                  <button type="button" className="btn ghost sm" disabled={queueBusy} onClick={() => run('requeue_message', q.id)}>Send again</button>
                  <button type="button" className="icon-btn" aria-label={`Dismiss message: ${q.text.slice(0, 60)}`} title="Dismiss" disabled={queueBusy} onClick={() => run('dismiss_message', q.id)}><Icon name="close" size={15} /></button>
                </div>
              ) : (
                <div className="queued-actions" role="group" aria-label="Queued message actions">
                  <button type="button" className="icon-btn danger" aria-label={`Remove message: ${q.text.slice(0, 60)}`} title="Remove" disabled={queueBusy} onClick={() => remove(q)}><Icon name="trash" size={15} /></button>
                  <button type="button" className="icon-btn" aria-label={`Edit message: ${q.text.slice(0, 60)}`} title="Edit" disabled={queueBusy} onClick={() => setEditing(q.id)}><Icon name="pencil" size={15} /></button>
                  {offer === q.id
                    ? <button type="button" className="btn ghost sm" disabled={queueBusy} title="Stop the agent's current turn, then send this" onClick={() => run('send_now', q.id, { interrupt: true })}>Interrupt and send</button>
                    : <button type="button" className="btn ghost sm" disabled={queueBusy} title={sendNow.title} onClick={() => run('send_now', q.id, { now: true })}>{sendNow.label}</button>}
                </div>
              )}
              <span className="queued-when" key={q.status === 'delivering' ? 'sending' : unsure(q) ? 'unconfirmed' : timed ? 'scheduled' : 'queued'}>
                {unsure(q) ? 'Not confirmed. Look whether it is above' : <><Icon name="clock" size={13} />{q.status === 'delivering' ? 'Sending' : timed ? `Sends ${when(new Date(q.due_at * 1000).toISOString())}` : 'Queued'}</>}
              </span>
            </div>
          </div>
        );
      })}
      {(problem || note) && <p className="queued-note" role={problem ? 'alert' : 'status'}>{problem || note}</p>}
    </div>
  );
}

/** The words of a message that waits, being changed. */
export function EditQueued({ q, timed, busy = false, onCancel, onSave }: { q: Queued; timed: boolean; busy?: boolean; onCancel: () => void; onSave: (text: string, due_at?: number) => void }) {
  const [text, setText] = useState(q.text);
  const [at, setAt] = useState(timed ? localInput(new Date(q.due_at * 1000)) : '');
  const field = useRef<HTMLTextAreaElement>(null);
  useEffect(() => { const el = field.current; el?.focus(); el?.setSelectionRange(el.value.length, el.value.length); }, []);
  const time = Date.parse(at);
  const ready = !busy && Boolean(text.trim()) && (!timed || time > Date.now());
  const save = () => { if (ready) onSave(text, timed ? Math.floor(time / 1000) : undefined); };
  return (
    <form className="queued-edit" onSubmit={(e) => { e.preventDefault(); save(); }}
      onKeyDown={(e) => { if (e.key === 'Escape') { e.stopPropagation(); if (!busy) onCancel(); } else if (e.key === 'Enter' && (e.ctrlKey || e.metaKey)) { e.preventDefault(); save(); } }}>
      <textarea ref={field} aria-label="Edit queued message" value={text} onChange={(e) => setText(e.target.value)} rows={2} disabled={busy} />
      <div className="queued-edit-foot">
        {timed && <label>Send at <input type="datetime-local" value={at} onChange={(e) => setAt(e.target.value)} disabled={busy} /></label>}
        <button type="button" className="btn ghost sm" disabled={busy} onClick={onCancel}>Cancel</button>
        <button type="submit" className="btn primary sm" disabled={!ready}>{busy ? 'Saving...' : 'Save'}</button>
      </div>
    </form>
  );
}
