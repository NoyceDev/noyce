// A task for several agents: a row for each step, with who does it, where, and how it stands. A tap
// opens its chat. One on a computer this window cannot switch to is read and answered in a panel.
import { useCallback, useEffect, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { askJake, taskWords, type JakeStep, type JakeTask } from '../../data/jake';
import type { Source } from '../../data/source';
import { AgentMark } from '../AgentMark';
import { useFocusTrap } from '../focus-trap';
import { Icon } from '../Icon';
import { ReplyMarkdown } from '../ReplyMarkdown';

const HOW: Record<JakeStep['how'], [word: string, icon: string | null]> = {
  next: ['Next', null], waits: ['Waiting', 'clock'], sending: ['On its way', null], working: ['Working', null], back: ['Bringing it back', null],
  done: ['Done', 'check'], changes: ['Wants changes', 'reply'], asks: ['Needs you', 'info'], stopped: ['Stopped', 'close'],
};

export function Steps({ task, onOpen }: { task: JakeTask; onOpen: (step: JakeStep) => void }) {
  return (
    <ol className="jake-steps" aria-label="Steps">
      {task.rows?.map((it) => {
        const [word, icon] = HOW[it.how];
        const how = it.how === 'waits' ? taskWords(task) : it.round > 1 && it.how !== 'next' ? `${word}, round ${it.round}` : word;
        const inside = <>
          <AgentMark agent={it.agent ?? ''} name={it.who} size={18} />
          <span className="jake-step-text">
            <span><strong>{it.who}</strong> <span className="jake-step-on">on {it.on}</span></span>
            <span className="jake-step-what">{it.what}</span>
            <span className="jake-step-how">{icon ? <Icon name={icon} size={13} /> : <i aria-hidden="true" />}{how}</span>
          </span>
        </>;
        return (
          <li key={it.place} data-how={it.how}>
            {it.chat ? <button type="button" title={`Open the chat of ${it.who}`} onClick={() => onOpen(it)}>{inside}<Icon name="chevronRight" size={14} /></button> : <div>{inside}</div>}
          </li>
        );
      })}
    </ol>
  );
}

type Talk = { on: string | null; busy: boolean; messages: { id: string; mine: boolean; text: string; at: string }[] };

/** The chat of a step on another computer. */
export function StepChat({ source, step, onClose }: { source: Source; step: JakeStep; onClose: () => void }) {
  const [talk, setTalk] = useState<Talk | null>(null);
  const [error, setError] = useState('');
  const [text, setText] = useState('');
  const [sending, setSending] = useState(false);
  const dialog = useRef<HTMLDivElement>(null);
  const end = useRef<HTMLDivElement>(null);
  const back = useRef(document.activeElement);
  const id = step.step;
  const load = useCallback((more: Record<string, unknown> = {}) => askJake<Talk>(source, 'step_chat', { step: id, ...more })
    .then((it) => { setTalk(it); setError(''); return true; }, (e: Error) => { setError(e.message); return false; }), [source, id]);
  useFocusTrap(dialog);
  useEffect(() => {
    void load();
    dialog.current?.querySelector<HTMLElement>('textarea')?.focus({ preventScroll: true });
    const timer = window.setInterval(() => { if (!document.hidden) void load(); }, 4000);
    return () => { window.clearInterval(timer); (back.current as HTMLElement | null)?.focus?.({ preventScroll: true }); };
  }, [load]);
  const newest = talk?.messages.at(-1)?.id;
  useEffect(() => { end.current?.scrollIntoView({ block: 'end' }); }, [newest]);
  const send = async () => {
    const said = text.trim();
    if (!said || sending) return;
    setSending(true);
    if (await load({ text: said })) setText('');
    setSending(false);
  };
  return createPortal(
    <div className="step-chat-back" onPointerDown={(e) => { if (e.target === e.currentTarget) onClose(); }}>
      <div ref={dialog} className="step-chat" role="dialog" aria-modal="true" aria-label={`${step.who} on ${step.on}`} onKeyDown={(e) => { if (e.key === 'Escape') { e.stopPropagation(); onClose(); } }}>
        <div className="step-chat-head">
          <AgentMark agent={step.agent ?? ''} name={step.who} size={20} />
          <span className="grow"><strong>{step.who}</strong><span>on {step.on}{talk?.busy ? ' \u00b7 working' : ''}</span></span>
          <button type="button" className="icon-btn" aria-label="Close" title="Close" onClick={onClose}><Icon name="close" size={16} /></button>
        </div>
        <div className="step-chat-log" role="log" aria-label="Messages" tabIndex={0}>
          {talk?.messages.map((it) => <div key={it.id} data-mine={it.mine || undefined}><span className="sr-only">{it.mine ? 'Asked: ' : `${step.who}: `}</span><ReplyMarkdown text={it.text} /></div>)}
          {!talk && !error && <p role="status">Loading the chat</p>}
          {talk?.messages.length === 0 && <p>Nothing was said yet.</p>}
          <div ref={end} />
        </div>
        {error && <p className="jake-error" role="alert">{error}</p>}
        <form onSubmit={(e) => { e.preventDefault(); void send(); }}>
          <textarea rows={1} value={text} aria-label={`Message to ${step.who}`} placeholder={`Message ${step.who}`} onChange={(e) => setText(e.target.value)}
            onKeyDown={(e) => { if (e.key === 'Enter' && !e.shiftKey && !e.nativeEvent.isComposing) { e.preventDefault(); void send(); } }} />
          <button type="submit" className="icon-btn" aria-label="Send" title="Send" disabled={!text.trim() || sending}><Icon name="send" size={18} /></button>
        </form>
      </div>
    </div>,
    document.body,
  );
}
