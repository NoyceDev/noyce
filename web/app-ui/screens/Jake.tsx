// Jake: one lasting conversation, like texting a person. What he found, finished or needs comes
// as a message of his and is answered under it; everything else about him is behind his name.
import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from 'react';
import {
  askJake, dueWords, repliesTo, rowsOf, taskName, taskWords, useJakeState, useJakeThread,
  type JakeDraft, type JakeListItem, type JakeReply, type JakeState, type JakeTask,
} from '../data/jake';
import { announceChange } from '../data/changes';
import type { Source } from '../data/source';
import { compact, money } from '../ui/format';
import { Icon } from '../ui/Icon';
import { JakeFace, JakeMark } from '../ui/jake/JakeFace';
import { ReplyMarkdown } from '../ui/ReplyMarkdown';
import { Switch } from './Settings';

const TRY = ['What can you do for me?', 'Remind me in 20 minutes to stretch', 'What is running right now?', 'Start a list for today'];

const REPLY: Record<JakeReply, string> = {
  start: 'Start on it', later: 'Not now', send: 'Send it', discard: 'Throw it away', 'open-chat': 'Open its chat',
  'open-link': 'Open', settings: 'Choose the project', again: 'Try again',
};
const DRAFT: Record<string, string> = {
  draft_pr_early: 'Draft pull request', pr_ready: 'Pull request', pr_comment: 'Comment on the pull request', issue_comment: 'Comment on the ticket',
  message: 'Message', merge: 'Merge', deploy: 'Deploy', desktop_step: 'Step on this computer',
};
const SENT: Record<JakeDraft['state'], string> = {
  draft: 'Not sent', approved: 'Sending', publishing: 'Sending', published: 'Sent', failed: 'Could not be sent', discarded: 'Thrown away',
};

export function Jake({ source, onOpenChat, onOpenSettings }: { source: Source; onOpenChat: (id: string) => void; onOpenSettings: () => void }) {
  const { state, error: stateError, setState, load } = useJakeState(source);
  const { messages, typing, doing, loaded, error, say, load: reload } = useJakeThread(source);
  const [about, setAbout] = useState(false);
  const [busy, setBusy] = useState('');
  const [notice, setNotice] = useState('');
  const list = useRef<HTMLDivElement>(null);
  const atEnd = useRef(true);

  const run = async (key: string, op: string, more: Record<string, unknown>) => {
    setBusy(key); setNotice('');
    try { setState(await askJake(source, op, more)); announceChange(source, ['jake']); }
    catch (e) { setNotice((e as Error).message); void load(); }
    finally { setBusy(''); }
  };

  // Ticked at once; the answer, or a reload when it failed, has the last word.
  const tick = (id: number, done: boolean) => {
    setState((s) => s && { ...s, lists: s.lists.map((it) => (it.id === id ? { ...it, done_at: done ? new Date().toISOString() : null } : it)) });
    void run(`l${id}`, 'tick', { id, done });
  };

  // The newest message stays in view, unless the person is reading further up.
  const newest = messages.at(-1)?.id;
  useLayoutEffect(() => {
    const el = list.current;
    if (el && atEnd.current) el.scrollTop = el.scrollHeight;
  }, [newest, typing, doing, loaded, state]);
  useEffect(() => {
    const el = list.current;
    if (!el || typeof ResizeObserver !== 'function') return undefined;
    const keep = new ResizeObserver(() => { if (atEnd.current) el.scrollTop = el.scrollHeight; });
    keep.observe(el);
    if (el.firstElementChild) keep.observe(el.firstElementChild);
    return () => keep.disconnect();
  }, []);

  const send = (text: string) => { atEnd.current = true; void say(text); };
  const reply = (kind: JakeReply, id: string, task: JakeTask | undefined) => {
    if (kind === 'again') { const it = messages.find((m) => m.id === id); if (it) void say(it.text, id); return; }
    if (kind === 'settings') { onOpenSettings(); return; }
    const item = state?.brief.find((it) => `news-${it.id}` === id);
    if (kind === 'open-link') { if (item?.event.url) window.open(item.event.url, '_blank', 'noopener'); return; }
    if (!task) return;
    if (kind === 'open-chat') { const at = task.steps.findLast((it) => it.run_id)?.run_id; if (at) onOpenChat(at); return; }
    const seen = Object.fromEntries(task.outbox.map((it) => [it.id, it.body]));
    void run(id, { start: 'start', later: 'cancel', send: 'approve', discard: 'discard' }[kind], { task: task.task.id, ...(kind === 'send' ? { seen } : {}) });
  };

  const mood = state?.mood ?? 'watching';
  const line = typing ? 'Typing' : state?.line ?? '';
  const empty = loaded && messages.length === 0;
  const failed = !loaded && (error || stateError);
  return (
    <main className="panel jake" data-about={about || undefined}>
      <section className="jake-talk" aria-label="Conversation with Jake">
        <header className="jake-head">
          <button type="button" className="jake-who" aria-expanded={about} aria-controls={about ? 'jake-about' : undefined} onClick={() => setAbout(!about)}>
            {empty ? <JakeMark size={32} /> : <JakeFace mood={mood} size={40} follow />}
            <span className="jake-name"><strong>Jake</strong><span className="ellipsis" role="status">{line}</span></span>
            <Icon name="chevronRight" size={14} />
          </button>
        </header>
        <div className="jake-thread" ref={list} tabIndex={0} role="log" aria-label="Messages" onScroll={(e) => { const el = e.currentTarget; atEnd.current = el.scrollHeight - el.scrollTop - el.clientHeight < 60; }}>
          <div className="jake-column">
            {failed && <div className="jake-hello"><p>{failed}</p><button type="button" className="btn outline" onClick={() => { void load(); void reload(); }}>Try again</button></div>}
            {empty && (
              <div className="jake-hello">
                <JakeFace mood={mood} size={112} follow />
                <h1>Hi, I&rsquo;m Jake.</h1>
                <p>Text me like you would a colleague. I keep your lists and reminders, answer questions about your projects, and can take tickets off your hands.</p>
                <div className="jake-replies">{TRY.map((it) => <button key={it} type="button" className="jake-reply" onClick={() => send(it)}>{it}</button>)}</div>
              </div>
            )}
            {rowsOf(messages).map(({ message: it, day, first, last }) => {
              const task = state?.tasks.find((t) => t.task.id === it.task_id);
              const replies = repliesTo(it, messages, state);
              const drafts = replies.includes('send') || it.about === 'draft_ready' || it.about === 'sent' ? task?.outbox.filter((d) => d.state !== 'discarded') ?? [] : [];
              return (
                <div key={it.id} className="jake-row" data-mine={it.mine || undefined} data-first={first || undefined} data-last={last || undefined}>
                  {day && <div className="jake-day"><span>{day}</span></div>}
                  <div className="jake-bubble" title={new Date(it.at).toLocaleString()}>
                    <span className="sr-only">{it.mine ? 'You: ' : 'Jake: '}</span>
                    {it.about === 'reminder' && <span className="jake-tag"><Icon name="clock" size={13} />Reminder</span>}
                    {it.mine ? it.text : <ReplyMarkdown text={it.text} />}
                    {last && <time dateTime={it.at}>{new Date(it.at).toLocaleTimeString(undefined, { hour: 'numeric', minute: '2-digit' })}</time>}
                  </div>
                  {drafts.map((d) => <Draft key={d.id} draft={d} />)}
                  {it.error && <p className="jake-error" role="alert">Not answered. {it.error}</p>}
                  {replies.length > 0 && (
                    <div className="jake-replies">
                      {replies.map((r) => <button key={r} type="button" className="jake-reply" data-main={r === 'send' || r === 'start' || undefined} disabled={busy === it.id} onClick={() => reply(r, it.id, task)}>{busy === it.id && r === 'send' ? 'Sending' : REPLY[r]}</button>)}
                    </div>
                  )}
                </div>
              );
            })}
            {typing && (
              <div className="jake-row" data-first data-last>
                <div className="jake-bubble jake-typing"><span className="jake-dots" role="img" aria-label="Jake is typing"><i /><i /><i /></span>{doing && <span className="jake-doing">{doing}</span>}</div>
              </div>
            )}
          </div>
        </div>
        {(notice || (loaded && stateError)) && <p className="jake-notice" role="alert">{notice || stateError}</p>}
        <Write onSend={send} onWake={() => { void askJake(source, 'wake').catch(() => undefined); }} />
      </section>
      {about && <About source={source} state={state} run={run} onTick={tick} busy={busy} onClose={() => setAbout(false)} onOpenSettings={onOpenSettings} />}
    </main>
  );
}

/** Something he wrote for others, as an attachment that opens in place. */
function Draft({ draft }: { draft: JakeDraft }) {
  const title = draft.body.split('\n').find((it) => it.trim())?.replace(/^#+\s*/, '') ?? '';
  const link = draft.external_ref && /^https:\/\//.test(draft.external_ref) ? draft.external_ref : null;
  return (
    <details className="jake-card">
      <summary>
        <Icon name={draft.kind === 'pr_ready' || draft.kind === 'draft_pr_early' ? 'branch' : 'quote'} size={16} />
        <span className="jake-card-text"><strong className="ellipsis">{title}</strong><span>{DRAFT[draft.kind] ?? 'Draft'} &middot; {SENT[draft.state]}</span></span>
        <Icon name="chevronRight" size={14} />
      </summary>
      <div className="jake-card-body">
        <ReplyMarkdown text={draft.body} />
        {draft.error && <p className="jake-error">{draft.error}</p>}
        {link && <a className="btn sm outline" href={link} target="_blank" rel="noreferrer"><Icon name="external" size={13} />Open it</a>}
      </div>
    </details>
  );
}

function Write({ onSend, onWake }: { onSend: (text: string) => void; onWake: () => void }) {
  const [text, setText] = useState(() => { try { return sessionStorage.getItem('jake-draft') ?? ''; } catch { return ''; } });
  const box = useRef<HTMLTextAreaElement>(null);
  useEffect(() => { try { sessionStorage.setItem('jake-draft', text); } catch { /* private window */ } }, [text]);
  useLayoutEffect(() => {
    const el = box.current;
    if (!el) return;
    el.style.height = 'auto';
    el.style.height = `${el.scrollHeight}px`;
  }, [text]);
  const send = () => { if (!text.trim()) return; onSend(text.trim()); setText(''); box.current?.focus(); };
  return (
    <form className="jake-write" onSubmit={(e) => { e.preventDefault(); send(); }}>
      <textarea ref={box} rows={1} value={text} placeholder="Message Jake" aria-label="Message Jake" enterKeyHint="send" onFocus={onWake} onChange={(e) => setText(e.target.value)}
        onKeyDown={(e) => { if (e.key === 'Enter' && !e.shiftKey && !e.nativeEvent.isComposing) { e.preventDefault(); send(); } }} />
      <button type="submit" className="jake-send" aria-label="Send" disabled={!text.trim()}><Icon name="send" size={18} /></button>
    </form>
  );
}

type Run = (key: string, op: string, more: Record<string, unknown>) => Promise<void>;

/** Behind his name: what he works on, will remind of, keeps and remembers. */
function About({ source, state, run, onTick, busy, onClose, onOpenSettings }: { source: Source; state: JakeState | null; run: Run; onTick: (id: number, done: boolean) => void; busy: string; onClose: () => void; onOpenSettings: () => void }) {
  const [, redraw] = useState(0);
  useEffect(() => { const timer = window.setInterval(() => redraw((n) => n + 1), 30_000); return () => window.clearInterval(timer); }, []);
  const head = useRef<HTMLHeadingElement>(null);
  useEffect(() => { head.current?.focus(); }, []);
  useEffect(() => {
    const escape = (e: KeyboardEvent) => { if (e.key === 'Escape' && !e.defaultPrevented && !document.querySelector('dialog[open], [aria-modal="true"]')) onClose(); };
    document.addEventListener('keydown', escape);
    return () => document.removeEventListener('keydown', escape);
  }, [onClose]);
  if (!state) return null;
  const { settings, tasks, reminders, usage_today: used } = state;
  const lists = [...new Set(state.lists.map((it) => it.list))].map((name): [string, JakeListItem[]] => [name, state.lists.filter((it) => it.list === name)]);
  return (
    <aside className="jake-about" id="jake-about" aria-label="About Jake">
      <div className="jake-about-head"><h2 ref={head} tabIndex={-1}>Jake</h2><button type="button" className="icon-btn" aria-label="Close" onClick={onClose}><Icon name="close" size={16} /></button></div>
      <div className="jake-toggle">
        <span><strong>Take on tickets</strong><span>{settings.enabled ? settings.paused ? 'Paused. He starts nothing new.' : 'He watches the sources you chose.' : 'Off. You can still text him.'}</span></span>
        <Switch label="Take on tickets" on={settings.enabled} disabled={busy === 'enabled'} onChange={(enabled) => void run('enabled', 'settings', { settings: { enabled } })} />
      </div>
      {settings.enabled && <button type="button" className="btn outline" disabled={busy === 'paused'} onClick={() => void run('paused', 'settings', { settings: { paused: !settings.paused } })}>{settings.paused ? 'Go on' : 'Pause'}</button>}
      <Part title="Working on" none="Nothing at the moment." empty={tasks.length === 0}>
        {tasks.map((it) => (
          <li key={it.task.id}>
            <span className="jake-item"><strong>{taskName(it)}</strong><span>{taskWords(it)}</span></span>
            {['queued', 'running', 'waiting'].includes(it.task.status) && <button type="button" className="btn sm ghost" disabled={busy === it.task.id} aria-label={`Stop ${taskName(it)}`} onClick={() => void run(it.task.id, 'cancel', { task: it.task.id })}>Stop</button>}
          </li>
        ))}
      </Part>
      <Part title="Reminders" none="None set. Text him &ldquo;remind me at 4 to&hellip;&rdquo;" empty={reminders.length === 0}>
        {reminders.map((it) => (
          <li key={it.id}>
            <span className="jake-item"><strong>{it.text}</strong><span>{dueWords(it.due_at)}{it.repeat === 'never' ? '' : `, ${it.repeat}`}</span></span>
            <button type="button" className="icon-btn" aria-label={`Cancel reminder: ${it.text}`} disabled={busy === `r${it.id}`} onClick={() => void run(`r${it.id}`, 'unremind', { id: it.id })}><Icon name="close" size={14} /></button>
          </li>
        ))}
      </Part>
      {lists.map(([name, items]) => (
        <Part key={name} title={name[0].toUpperCase() + name.slice(1)} empty={false}>
          {items.map((it) => (
            <li key={it.id}>
              <label className="jake-check" data-done={it.done_at ? true : undefined}><input type="checkbox" className="control-check" checked={Boolean(it.done_at)} onChange={(e) => onTick(it.id, e.target.checked)} /><span>{it.text}</span></label>
              <button type="button" className="icon-btn" aria-label={`Remove ${it.text}`} onClick={() => void run(`l${it.id}`, 'tick', { id: it.id })}><Icon name="close" size={14} /></button>
            </li>
          ))}
        </Part>
      ))}
      <Memory source={source} />
      <p className="jake-used">{used.input_tokens + used.output_tokens === 0 ? 'No tokens used today.' : `Used today: ${compact(used.input_tokens + used.output_tokens)} tokens${used.cost_usd === null ? ', cost not known' : `, about ${money(used.cost_usd, 'exact')} at API prices`}.`}</p>
      <button type="button" className="btn outline" onClick={onOpenSettings}><Icon name="settings" size={15} />Jake&rsquo;s settings</button>
    </aside>
  );
}

function Part({ title, none, empty, children }: { title: string; none?: ReactNode; empty: boolean; children: ReactNode }) {
  return <section className="jake-part"><h3>{title}</h3>{empty ? <p>{none}</p> : <ul>{children}</ul>}</section>;
}

/** What he remembers about the person: a text of theirs, to read and change. */
function Memory({ source }: { source: Source }) {
  const [saved, setSaved] = useState<string | null>(null);
  const [text, setText] = useState('');
  const [note, setNote] = useState('');
  useEffect(() => {
    let live = true;
    askJake<{ text: string }>(source, 'memory').then((it) => { if (live) { setSaved(it.text); setText(it.text); } }, (e: Error) => { if (live) setNote(e.message); });
    return () => { live = false; };
  }, [source]);
  const save = async () => {
    try { const it = await askJake<{ text: string }>(source, 'memory', { text }); setSaved(it.text); setNote('Saved.'); } catch (e) { setNote((e as Error).message); }
  };
  return (
    <section className="jake-part">
      <h3>What he knows about you</h3>
      <textarea className="jake-memory" aria-label="What Jake knows about you" value={text} disabled={saved === null} placeholder="Nothing yet. Tell him, or write it here." onChange={(e) => { setText(e.target.value); setNote(''); }} />
      <div className="jake-memory-foot">{note && <span role="status">{note}</span>}{saved !== null && text !== saved && <button type="button" className="btn sm primary" onClick={() => void save()}>Save</button>}</div>
    </section>
  );
}
