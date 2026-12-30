// A chat's record in the console: the State section of Overview, the marks on a message, and the
// line that says a chat was continued from another agent.
import { type ReactNode, useCallback, useEffect, useRef, useState } from 'react';
import { EmptyState } from './Primitives';
import type { Chat, Source } from '../data/source';
import { conversationKey } from '../data/snapshot-chats';
import { Icon } from './Icon';
import { MetaState } from './MetaState';
import { reason } from './format';
import { useViewportMenu } from './use-viewport-menu';
import { type ChatState, type DeliveredHandoff, STATE_CHANGED, count, handoffWords, markState, originWords, testWords } from './chat-state';

/** Rows of a part at first, and how many each press adds: a long chat has hundreds. */
const SHOWN = 5;
const MORE = 20;
const TASK_WORDS = { open: 'To do', in_progress: 'In progress', done: 'Done', dropped: 'Dropped' } as const;

function Part({ title, children }: { title: string; children: ReactNode }) {
  return <section className="state-part"><h4 className="ov-subhead">{title}</h4>{children}</section>;
}

function Few<T>({ of, children }: { of: T[]; children: (item: T, index: number) => ReactNode }) {
  const [shown, setShown] = useState(SHOWN);
  const left = of.length - shown;
  return <>
    {of.slice(0, shown).map(children)}
    {left > 0 && <button type="button" className="see-more" onClick={() => setShown(shown + MORE)}>{left} more</button>}
  </>;
}

/** A command on one line, without the folder it ran in; the whole of it on hover. */
function Ran({ command, bad, children }: { command: string; bad: boolean; children: ReactNode }) {
  return (
    <div className="state-ran">
      <code className="ellipsis" title={command}>{command.replace(/^cd .*? && /, '')}</code>
      <span className={bad ? 'state-bad' : 'faint'}>{children}</span>
    </div>
  );
}

export function StateSection({ source, chat }: { source: Source; chat: Chat }) {
  const conversation = conversationKey(chat);
  const memory = `noyce:state-open:${conversation}`;
  const [open, setOpen] = useState(false);
  const [state, setState] = useState<ChatState | null>(null);
  const [error, setError] = useState('');
  const [naming, setNaming] = useState<string | null>(null);

  useEffect(() => {
    setState(null);
    setNaming(null);
    try { setOpen(localStorage.getItem(memory) === '1'); } catch { setOpen(false); }
  }, [memory]);
  const toggle = () => setOpen((was) => {
    try { if (was) localStorage.removeItem(memory); else localStorage.setItem(memory, '1'); } catch { /* It stays for this visit. */ }
    return !was;
  });

  // Only the newest read counts: an older one can answer after it. The id keeps a read after a
  // change from sharing the answer of one sent before it.
  const reads = useRef(0);
  const load = useCallback(() => {
    const read = ++reads.current;
    source.command({ type: 'chat_state', session_id: chat.id, request_id: `state-${read}` }, 'chat_state', 30000)
      .then((reply) => { if (read === reads.current) { setError(''); setState(reply.state as ChatState); } })
      .catch((cause: unknown) => read === reads.current && setError(`Could not read this chat's state: ${reason(cause, 'the desktop did not answer')}.`));
  }, [source, chat.id]);
  // Read again when a turn starts or ends, not on every step.
  useEffect(() => { load(); }, [load, chat.state]);
  useEffect(() => {
    window.addEventListener(STATE_CHANGED, load);
    return () => window.removeEventListener(STATE_CHANGED, load);
  }, [load]);

  const change = (action: string, id: string, text?: string) => {
    setError('');
    markState(source, chat.id, { action, id, ...(text ? { text } : {}) })
      .catch((cause: unknown) => setError(`Could not save that: ${reason(cause, 'the desktop did not answer')}.`));
  };

  // Latest first, like the rest of the pane: only the first few show.
  const latest = [...state?.requests ?? []].reverse();
  const asks = latest.filter((r) => r.kind !== 'constraint');
  const waiting = asks.filter((r) => r.state === 'open' || r.state === 'possibly_done');
  const done = asks.filter((r) => r.state === 'done');
  const rules = latest.filter((r) => r.kind === 'constraint' && r.state === 'open');
  const decisions = [...state?.decisions ?? []].reverse();
  const tasks = state?.tasks.filter((task) => task.status === 'open' || task.status === 'in_progress') ?? [];
  const finished = state?.tasks.filter((task) => task.status === 'done') ?? [];
  const failures = state?.failures.filter((failure) => !failure.resolved) ?? [];
  const files = state?.files.filter((file) => file.changes > 0) ?? [];
  const topic = state?.topics[state.current_topic];
  const earlier = state?.topics.filter((other) => other !== topic) ?? [];
  const nothing = state && !state.topics.length;
  const meta = !state ? '' : waiting.length ? `${waiting.length} open` : 'Nothing open';

  const row = (request: (typeof asks)[number]) => (
    <div key={request.id} className="state-row">
      <label className="grow">
        <input type="checkbox" className="control-check" checked={request.state === 'done'}
          onChange={(event) => change(event.target.checked ? 'close_request' : 'reopen_request', request.id)} />
        <span className="state-text" title={request.text}>{request.text}{request.state === 'possibly_done' && <span className="faint"> (may be done)</span>}</span>
      </label>
      {request.state !== 'done' && <button type="button" className="icon-btn" aria-label={`Not a request: ${request.text}`} title="Not a request" onClick={() => change('drop_request', request.id)}><Icon name="close" size={14} /></button>}
    </div>
  );

  return (
    <div>
      <button type="button" className="ov-row" aria-expanded={open} title="What is open, decided, changed and failing in this chat. The next agent gets it when you switch." onClick={toggle}>
        <Icon name="layers" /><span className="grow">State</span>
        <MetaState text={meta} empty={meta === 'Nothing open'} />
        <Icon name={open ? 'chevronDown' : 'chevronRight'} size={14} />
      </button>
      {open && (
        <div className="ov-sec-body state-body">
          {error && <p className="error" role="alert">{error}</p>}
          {nothing && <EmptyState size="inline" title="Nothing yet." reason="This fills in as the chat goes on." />}
          {topic && (
            <Part title="Topic">
              {naming === null ? (
                <div className="state-row">
                  <span className="grow">{topic.label}</span>
                  <button type="button" className="icon-btn" aria-label="Rename topic" title="Rename" onClick={() => setNaming(topic.label)}><Icon name="pencil" size={15} /></button>
                </div>
              ) : (
                <form className="ov-inline" onSubmit={(event) => { event.preventDefault(); if (naming.trim()) change('rename_topic', topic.id, naming.trim()); setNaming(null); }}>
                  <input className="input" autoFocus aria-label="Topic name" maxLength={120} value={naming} onChange={(event) => setNaming(event.target.value)}
                    onKeyDown={(event) => { if (event.key === 'Escape') { event.stopPropagation(); setNaming(null); } }} />
                  <button type="submit" className="btn sm">Save</button>
                </form>
              )}
              {earlier.length > 0 && (
                <details>
                  <summary>{count(earlier.length, 'other topic')}</summary>
                  <Few of={[...earlier].reverse()}>{(other) => <p key={other.id} className="state-line">{other.label}</p>}</Few>
                  {state && state.current_topic > 0 && <button type="button" className="btn sm" onClick={() => change('join_topic', topic.id)}>This is the same topic as before</button>}
                </details>
              )}
            </Part>
          )}
          {asks.length > 0 && (
            <Part title="Requests">
              <Few of={waiting}>{row}</Few>
              {done.length > 0 && <details><summary>{done.length} done</summary><Few of={done}>{row}</Few></details>}
            </Part>
          )}
          {rules.length > 0 && (
            <Part title="Rules you set">
              <Few of={rules}>{(rule) => (
                <div key={rule.id} className="state-row"><span className="grow"><span className="state-text" title={rule.text}>{rule.text}</span></span>
                  <button type="button" className="icon-btn" aria-label={`Not a rule: ${rule.text}`} title="Not a rule" onClick={() => change('drop_request', rule.id)}><Icon name="close" size={14} /></button>
                </div>
              )}</Few>
            </Part>
          )}
          {tasks.length + finished.length > 0 && (
            <Part title="Tasks">
              <Few of={tasks}>{(task, index) => <p key={index} className="state-line"><span className="faint">{TASK_WORDS[task.status]}</span> {task.text}</p>}</Few>
              {finished.length > 0 && <details><summary>{finished.length} done</summary><Few of={finished}>{(task, index) => <p key={index} className="state-line">{task.text}</p>}</Few></details>}
            </Part>
          )}
          {(state?.tests.length ?? 0) + failures.length > 0 && (
            <Part title="Tests and commands">
              <Few of={state?.tests ?? []}>{(test) => <Ran key={`${test.command} ${test.at}`} command={test.command} bad={test.state === 'failing'}>{testWords(test)}</Ran>}</Few>
              <Few of={failures}>{(failure) => <Ran key={`${failure.command} ${failure.at}`} command={failure.command} bad>{failure.error || 'failed'}</Ran>}</Few>
            </Part>
          )}
          {decisions.length > 0 && (
            <Part title="Decisions">
              <Few of={decisions}>{(decision) => (
                <div key={decision.id} className="state-row"><span className="grow"><span className="state-text" title={decision.text}>{decision.text}</span><span className="faint state-origin">{originWords(decision.origin)}</span></span>
                  <button type="button" className="icon-btn danger" aria-label={`Remove decision: ${decision.text}`} title="Remove" onClick={() => change('drop_decision', decision.id)}><Icon name="trash" size={15} /></button>
                </div>
              )}</Few>
            </Part>
          )}
          {files.length > 0 && (
            <Part title="Files changed">
              <Few of={files}>{(file) => <p key={file.path} className="state-line ellipsis" title={file.path}>{file.path}</p>}</Few>
            </Part>
          )}
          {state?.recorded_since && <p className="ov-field-hint">Commands and files are recorded from {new Date(state.recorded_since).toLocaleString()} on. Earlier work is known only from the messages.</p>}
        </div>
      )}
    </div>
  );
}

const MARKS = [
  ['mark_decision', 'Mark as decision', 'Added to State as a decision.'],
  ['mark_request', 'Mark as request', 'Added to State as an open request.'],
  ['mark_constraint', 'Mark as a rule to keep', 'Added to State as a rule.'],
  ['new_topic', 'Start a new topic here', 'A new topic starts here.'],
] as const;

/** Puts a message on the chat's record. */
export function MessageMarks({ source, chatId, eventId, onToast }: { source: Source; chatId: string; eventId: string; onToast: (text: string) => void }) {
  const menu = useRef<HTMLDetailsElement>(null);
  const [open, setOpen] = useState(false);
  const popup = useViewportMenu<HTMLDivElement>(open, 'start');
  const close = () => { if (menu.current) menu.current.open = false; };
  useEffect(() => {
    if (!open) return;
    const away = (event: Event) => { if (!menu.current?.contains(event.target as Node)) close(); };
    document.addEventListener('pointerdown', away);
    // The menu is fixed to the window, so it closes when the chat moves under it.
    document.addEventListener('scroll', away, true);
    return () => {
      document.removeEventListener('pointerdown', away);
      document.removeEventListener('scroll', away, true);
    };
  }, [open]);
  // A message still on its way has no place in the record yet.
  if (eventId.startsWith('local-')) return null;
  return (
    <details ref={menu} className="message-marks" onToggle={(event) => setOpen(event.currentTarget.open)} onKeyDown={(event) => {
      if (event.key !== 'Escape' || !menu.current?.open) return;
      event.stopPropagation();
      close();
      menu.current.querySelector('summary')?.focus();
    }}>
      <summary className="icon-btn" aria-label="Mark this message" title="Mark this message"><Icon name="bookmark" size={15} /></summary>
      <div className="menu-backdrop sheet-only" aria-hidden="true" onClick={close} />
      <div ref={popup} className="menu" role="group" aria-label="Mark this message">
        <div className="label menu-head sheet-only"><span className="grow">Mark this message</span><button type="button" className="menu-close" aria-label="Close menu" onClick={close}><Icon name="close" size={16} /></button></div>
        {MARKS.map(([action, label, done]) => (
          <button key={action} type="button" className="menu-item" onClick={() => {
            close();
            markState(source, chatId, { action, event_id: eventId })
              .then(() => onToast(done), (cause: unknown) => onToast(`Could not save that: ${reason(cause, 'the desktop did not answer')}.`));
          }}>{label}</button>
        ))}
      </div>
    </details>
  );
}

/** The last handoff of a chat, read again when a turn starts or ends. */
export function useHandoff(source: Source, chat: Chat): DeliveredHandoff | null {
  const [handoff, setHandoff] = useState<DeliveredHandoff | null>(null);
  const conversation = conversationKey(chat);
  useEffect(() => { setHandoff(null); }, [conversation]);
  useEffect(() => {
    let live = true;
    // Desktops before 2.5 do not know this command; their chats show no line.
    source.command({ type: 'chat_handoff', session_id: chat.id }, 'chat_handoff')
      .then((reply) => { if (live) setHandoff((reply.handoff as DeliveredHandoff | null) ?? null); })
      .catch(() => undefined);
    return () => { live = false; };
  }, [source, chat.id, chat.agent, chat.state]);
  return handoff;
}

export function HandoffNotice({ handoff }: { handoff: DeliveredHandoff }) {
  return (
    <details className="handoff-notice">
      <summary><span>{handoffWords(handoff)}</span> <span className="handoff-notice-view">View brief</span></summary>
      <pre tabIndex={0} aria-label={`The brief ${handoff.to} got`}>{handoff.brief}</pre>
    </details>
  );
}
