// Jake: one lasting conversation, like texting a person. What he found, finished or needs comes
// as a message of his and is answered under it; everything else about him is behind his name.
import { sentFrom } from '../ui/touch-keyboard';
import { useCallback, useEffect, useLayoutEffect, useRef, useState, type ReactNode } from 'react';
import { createPortal } from 'react-dom';
import {
  JAKE_CHAT, NOT_APPROVED, askJake, dayName, dueWords, elsewhere, openTasks, outfitOf, repliesTo, rowsOf, stepToOpen, taskName, taskWords, useJakeState, useJakeThread,
  type JakeDraft, type JakeListItem, type JakeMessage, type JakeQuote, type JakeReply, type JakeState, type JakeStep, type JakeTask,
} from '../data/jake';
import { WaitingMessages } from './WaitingMessages';
import { announceChange, useDataChanged } from '../data/changes';
import type { Approval, Source } from '../data/source';
import { compact, money } from '../ui/format';
import { linkTone } from '../ui/link-status';
import { ToLatest } from '../ui/ToLatest';
import { Icon } from '../ui/Icon';
import { COMPOSER_HANDOFF, type ComposerHandoff } from '../ui/annotate';
import { type AgentTarget, putInBox, SendToAgent } from '../ui/SendToAgent';
import { insertQuote } from '../ui/side-chat';
import { Bubble, Quoted, plain, quoteOf } from '../ui/jake/Bubble';
import { ClearChat } from '../ui/jake/ClearChat';
import { JakeFace } from '../ui/jake/JakeFace';
import { JakeOnboarding } from '../ui/jake/JakeOnboarding';
import { farChatId, stepChatId } from '../data/step-chat';
import { Steps } from '../ui/jake/Steps';
import { Lightbox, type LightboxImage } from '../ui/Lightbox';
import { EmptyState } from '../ui/Primitives';
import { saveToDevice } from '../ui/save';
import { AttachmentThumb, uniqueNames } from '../shell/Composer';
import { validateAttachmentFiles } from '../shell/sources';
import type { Preview } from './ChatTools';
import { ReplyMarkdown } from '../ui/ReplyMarkdown';
import { LoadError } from '../ui/Skeleton';
import { Switch } from './Settings';
import { drafts } from '../ui/drafts';
import { useTransientNotice } from '../ui/live';
import { Toast } from '../ui/Toast';
import { NEEDS_KEY } from '../data/jake-sealed';

const TRY = ['What can you do for me?', 'Remind me in 20 minutes to stretch', 'What is running right now?', 'Start a list for today'];

// The first is said and shown; the ones with no word are clear from their picture.
const REPLY: Record<JakeReply, [name: string, icon: string, word?: string]> = {
  start: ['Start on it', 'forward', 'Start'], 'start-mine': ['Use my words and start', 'quote', 'Use my words'], refine: ['Refine first. Jake reads the project and puts it more clearly, and you look at it before anything starts. Uses extra tokens.', 'pencil', 'Refine first'], later: ['Not now', 'close'], send: ['Send it', 'send', 'Send'], discard: ['Throw it away', 'trash'],
  'open-chat': ['Open its chat', 'chats', 'Open'], 'open-link': ['Open', 'external', 'Open'], settings: ['Choose the project', 'folder', 'Project'], again: ['Try again', 'reload'],
};
/** A change to the calendar is done, not sent. */
const YES: [string, string, string] = ['Yes, do it', 'check', 'Yes'];
const DRAFT: Record<string, string> = {
  draft_pr_early: 'Draft pull request', pr_ready: 'Pull request', pr_comment: 'Comment on the pull request', issue_comment: 'Comment on the ticket',
  message: 'Message', mail: 'Mail', event: 'Your calendar', merge: 'Merge', deploy: 'Deploy', desktop_step: 'Step on this computer',
};
const SENT: Record<JakeDraft['state'], string> = {
  draft: 'Not sent', approved: 'Sending', publishing: 'Sending', published: 'Sent', failed: 'Could not be sent', discarded: 'Thrown away',
};

const DONE: Record<JakeDraft['state'], string> = {
  draft: 'Not done yet', approved: 'On its way', publishing: 'On its way', published: 'Done', failed: 'Could not be done', discarded: 'Thrown away',
};

/** Loads him from the account while his screen is open, for when no computer answers. */
const useAccount = (source: Source) => useEffect(() => source.openJake?.(), [source]);

export function Jake({ source, bar, onOpenChat, onOpenSettings }: { source: Source; /** Where his name goes. */ bar: HTMLElement | null; onOpenChat: (id: string) => void; onOpenSettings: () => void }) {
  useAccount(source);
  const { state, error: stateError, setState, load } = useJakeState(source);
  const { messages, typing, doing, loaded, error, say, react, star, back, earlier, load: reload } = useJakeThread(source);
  const asks = useAsks(source, state?.chats);
  const [about, setAbout] = useState(false);
  const [busy, setBusy] = useState('');
  const [notice, setNotice] = useState('');
  const [answering, setAnswering] = useState<JakeQuote | null>(null);
  const [finding, setFinding] = useState(false);
  const [target, setTarget] = useState<string | null>(null);
  const [picture, setPicture] = useState<LightboxImage | null>(null);
  // What came after the screen opened moves in; what was there already does not.
  const seen = useRef<Set<string> | null>(null);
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
  }, [newest, typing, doing, loaded, state, asks.length]);
  useEffect(() => {
    const el = list.current;
    if (!el || typeof ResizeObserver !== 'function') return undefined;
    const keep = new ResizeObserver(() => { if (atEnd.current) el.scrollTop = el.scrollHeight; });
    keep.observe(el);
    if (el.firstElementChild) keep.observe(el.firstElementChild);
    return () => keep.disconnect();
  }, []);

  useEffect(() => { if (loaded && !seen.current) seen.current = new Set(messages.map((it) => it.id)); }, [loaded, messages]);
  useEffect(() => {
    if (!notice) return undefined;
    const timer = window.setTimeout(() => setNotice(''), 5000);
    return () => window.clearTimeout(timer);
  }, [notice]);

  const send = (text: string, files: File[] = []) => { void say(text, { files, replyTo: answering }); setAnswering(null); };
  const answer = useCallback((quote: JakeQuote) => { setAnswering(quote); document.getElementById('jake-text')?.focus(); }, []);
  const jump = (id: string) => {
    const el = document.getElementById(`jake-${id}`);
    if (!el) return false;
    atEnd.current = false;
    el.scrollIntoView({ block: 'center', behavior: matchMedia('(prefers-reduced-motion: reduce)').matches ? 'auto' : 'smooth' });
    el.dataset.found = '';
    window.setTimeout(() => { delete el.dataset.found; }, 1400);
    return true;
  };
  // A message from longer ago is loaded first.
  useEffect(() => { if (target && jump(target)) setTarget(null); }, [target, messages]);
  const show = (it: { id: string; at?: string }) => { setFinding(false); setTarget(it.id); if (!messages.some((m) => m.id === it.id)) void back(it.at); };
  // What waits for the person is always here, however long ago he said so.
  const lost = loaded && earlier ? state?.tasks.find(({ task }) => task.status === 'drafted' && !messages.some((m) => m.task_id === task.id))?.task : undefined;
  useEffect(() => { if (lost) void back(lost.updated_at); }, [lost?.id]);
  // More of the past comes when the top is near; what is read stays where it is.
  const past = useRef<number | null>(null);
  const height = useRef(0);
  const scrolled = (el: HTMLDivElement) => {
    // Text that wraps differently or a picture that loads moves the end; the person did not.
    const near = el.scrollHeight - el.scrollTop - el.clientHeight < 60;
    atEnd.current = near || (atEnd.current && el.scrollHeight !== height.current);
    height.current = el.scrollHeight;
    if (el.scrollTop < 200 && earlier && past.current === null) { past.current = el.scrollHeight - el.scrollTop; void back(); }
  };
  const oldest = messages[0]?.id;
  useLayoutEffect(() => {
    const el = list.current;
    if (el && past.current !== null && !atEnd.current) el.scrollTop = el.scrollHeight - past.current;
    past.current = null;
  }, [oldest, earlier]);
  const view = (p: Preview) => {
    if (p.kind === 'image' && p.dataUrl) setPicture({ name: p.name, dataUrl: p.dataUrl });
    else void saveToDevice(p.name, { dataUrl: p.dataUrl, text: p.content });
  };
  const there = state && elsewhere(state);
  const openAt = (chat: string, machine: string | null | undefined, far: (machine: string) => string) => {
    const at = machine ?? there?.id;
    if (!at || at === state?.machines?.me) { onOpenChat(chat); return; }
    // A phone changes to that computer; a desktop opens it over the line between them.
    const remote = state?.machines?.list?.find((it) => it.id === at)?.remote;
    if (remote && source.connection?.hosts?.some((it) => it.id === remote && it.remoteEnabled)) { source.connection.selectHost?.(remote); onOpenChat(chat); return; }
    onOpenChat(far(at));
  };
  const openStep = (step: Pick<JakeStep, 'chat' | 'machine' | 'step'>) => openAt(step.chat!, step.machine, () => stepChatId(step.step!));
  const reply = (kind: JakeReply, id: string, task: JakeTask | undefined) => {
    if (kind === 'again') { const it = messages.find((m) => m.id === id); if (it) void say(it.text, { id, files: it.files, replyTo: it.reply_to }); return; }
    if (kind === 'settings') { onOpenSettings(); return; }
    const item = state?.brief.find((it) => `news-${it.id}` === id);
    if (kind === 'open-link') { if (item?.event.url) window.open(item.event.url, '_blank', 'noopener'); return; }
    const told = messages.find((m) => m.id === id);
    const chat = told?.chat_id;
    if (!task && !chat) return;
    if (kind === 'open-chat') {
      if (chat) { openAt(chat, told?.chat_on, (machine) => farChatId(machine, chat)); return; }
      const step = task && stepToOpen(task, state?.machines);
      if (step) openStep(step);
      return;
    }
    if (!task) return;
    // Their own message: it is Jake's next turn, and nothing else runs.
    if (kind === 'refine') { void say(`Refine ${taskName(task)} before you start it, and show me first.`); return; }
    if (kind === 'start-mine') { void run(id, 'start', { task: task.task.id, words: 'mine' }); return; }
    const seen = Object.fromEntries(task.outbox.map((it) => [it.id, it.body]));
    void run(id, { start: 'start', later: 'cancel', send: 'approve', discard: 'discard' }[kind], { task: task.task.id, ...(kind === 'send' ? { seen } : {}) });
  };

  if (state && !state.settings.met) return <JakeOnboarding source={source} state={state} onState={setState} />;
  const mood = state?.mood ?? 'watching';
  const here = !source.connection || source.connection.state === 'ready';
  const failed = !loaded && (error || stateError);
  const line = state?.account ? mood === 'waiting' ? `away \u00b7 ${state.line}` : 'away' : !here ? (source.connection!.state === 'approving' ? 'waiting: choose Accept in Noyce on your computer' : linkTone(source.connection!.state) === 'pending' ? 'connecting' : 'offline') : failed ? 'not available' : typing ? 'typing' : state?.away ? 'offline' : mood === 'waiting' || mood === 'working' ? `online \u00b7 ${state?.line}` : there ? `online on ${there.name}` : 'online';
  const quiet = loaded && !messages.some((it) => it.mine || it.task_id);
  const tries = <div className="jake-replies jake-try">{TRY.map((it) => <button key={it} type="button" className="jake-reply" onClick={() => send(it)}>{it}</button>)}</div>;
  // Cleared: he is there, but he has said nothing, so the words are the page's and not a message.
  const cleared = quiet && messages.length === 0 && !typing && asks.length === 0;
  return (
    <main className="panel jake" data-about={about || undefined}>
      <section className="jake-talk" aria-label="Conversation with Jake">
        {bar && createPortal(<>
          <button type="button" className="jake-who" aria-expanded={about} aria-controls={about ? 'jake-about' : undefined} onClick={() => setAbout(!about)}>
            <JakeFace mood={typing ? 'working' : mood} outfit={outfitOf(state)} size={40} follow />
            <span className="jake-name"><strong>Jake</strong><span className="jake-online" data-off={!here || failed || state?.away ? true : undefined}><i aria-hidden="true" /><span className="ellipsis" role="status">{line}</span></span></span>
          </button>
          <button type="button" className="icon-btn" aria-label="Search messages" title="Search" aria-expanded={finding} onClick={() => setFinding(!finding)}><Icon name="search" size={18} /></button>
        </>, bar)}
        {finding && <Find source={source} onPick={show} onClose={() => setFinding(false)} />}
        <SendToAgent.Provider value={TO_JAKE}>
        <div className="jake-thread" ref={list} tabIndex={0} role="log" aria-label="Messages" onScroll={(e) => scrolled(e.currentTarget)}>
          <div className="jake-column">
            {failed && <div className="jake-hello"><p>{failed}</p><button type="button" className="btn outline" onClick={() => { void load(); void reload(); }}>Try again</button>{(failed === NOT_APPROVED || failed === NEEDS_KEY) && <button type="button" className="btn primary" onClick={onOpenSettings}>Jake&rsquo;s settings</button>}</div>}
            {!loaded && !failed && <div className="jake-ghosts" role="status" aria-label="Loading the conversation"><i /><i data-mine /><i /><i /></div>}
            {rowsOf(messages).map((row) => {
              const it = row.message;
              const task = state?.tasks.find((t) => t.task.id === it.task_id);
              const replies = repliesTo(it, messages, state);
              const drafts = replies.includes('send') || it.about === 'draft_ready' || it.about === 'sent' ? task?.outbox.filter((d) => d.state !== 'discarded') ?? [] : [];
              const does = drafts.some((d) => d.kind === 'event');
              return (
                <Bubble key={it.id} source={source} row={row} isNew={Boolean(seen.current && !seen.current.has(it.id))} onReply={(m) => answer(quoteOf(m))} onReact={(id, emoji) => void react(id, emoji)} onStar={(id, on) => void star(id, on)} onJump={(id) => show({ id })} onView={view} onNotice={setNotice}>
                  {it.about === 'working' && task?.rows?.length ? <Steps task={task} onOpen={openStep} /> : null}
                  {drafts.map((d) => <Draft key={d.id} draft={d} />)}
                  {replies.includes('start-mine') && task ? <Refined task={task.task} /> : null}
                  {(it.waits || (task?.asked && it.task_id && messages.findLast((m) => m.task_id === it.task_id) === it)) && <p className="jake-waits">{it.waits ? 'Waits for his computer' : 'Your answer waits for his computer'}</p>}
                  {it.error && (
                    <div className="jake-failed">
                      <p role="alert">{it.error}</p>
                      <button type="button" className="icon-btn" aria-label="Try again" title="Try again" onClick={() => reply('again', it.id, task)}><Icon name="reload" size={16} /></button>
                    </div>
                  )}
                  {replies.length > 0 && !it.error && (
                    <div className="jake-replies">
                      {replies.map((r) => {
                        const [name, icon, word] = r === 'send' && does ? YES : REPLY[r];
                        return <button key={r} type="button" className="jake-reply" data-main={r === 'send' || r === 'start' || undefined} disabled={busy === it.id} aria-label={name} title={name} onClick={() => reply(r, it.id, task)}><Icon name={icon} size={16} />{busy === it.id && r === 'send' ? (does ? 'Doing it' : 'Sending') : word}</button>;
                      })}
                    </div>
                  )}
                </Bubble>
              );
            })}
            {cleared ? <div className="jake-welcome"><EmptyState size="fill" icon={<JakeFace mood={mood} outfit={outfitOf(state)} size={112} follow />} title="What should Jake do next?" reason="Text him anything, or start with one of these." action={tries} /></div> : quiet && tries}
            {asks.map((it) => <Ask key={it.id} ask={it} onAnswer={(yes) => source.decide(it.id, yes, false).then(() => announceChange(source, ['approvals']), (e: Error) => setNotice(e.message))} />)}
            <WaitingMessages source={source} chats={[JAKE_CHAT]} bubble={(text) => <div className="bubble">{text}</div>} onToast={setNotice} onSent={() => void reload()} />
            {typing && asks.length === 0 && (
              <div className="jake-row" data-first data-last data-new>
                <div className="jake-bubble jake-typing"><span className="jake-dots" role="img" aria-label="Jake is typing"><i /><i /><i /></span>{doing && <span className="jake-doing">{doing}</span>}</div>
              </div>
            )}
          </div>
        </div></SendToAgent.Provider>
        {(notice || (loaded && stateError) || state?.away) && <p className="jake-notice" role="alert">{notice || stateError || state?.away}{!notice && !stateError && state?.machines?.taken_off && <> <button type="button" className="link-btn" onClick={onOpenSettings}>Choose what happens to it</button></>}{!notice && !stateError && state?.away && state.machines?.choose === 'which' && <> <button type="button" className="link-btn" onClick={onOpenSettings}>Choose which one you keep</button></>}</p>}
        {!notice && !state?.away && state?.machines?.choose === 'which' && <p className="jake-notice" role="status">There is another Jake in your account. <button type="button" className="link-btn" onClick={onOpenSettings}>Choose which one you keep</button></p>}
        <ToLatest scroller={list} following={atEnd} />
        <Write kept={state?.account} onSend={send} answering={answering} onAnswerNot={() => setAnswering(null)} onWake={() => { void askJake(source, 'wake').catch(() => undefined); }} />
      </section>
      {picture && <SendToAgent.Provider value={TO_JAKE}><Lightbox image={picture} onClose={() => setPicture(null)} /></SendToAgent.Provider>}
      {about && <About source={source} state={state} run={run} onTick={tick} busy={busy} onClose={() => setAbout(false)} onCleared={() => { setAbout(false); void reload(); }} onOpenSettings={onOpenSettings} />}
    </main>
  );
}

/** What he wants to do for others to see, and waits for: a comment, a message, a merge. */
function useAsks(source: Source, chats: string[] | undefined): Approval[] {
  const [all, setAll] = useState<Approval[]>([]);
  const load = useCallback(() => { source.approvals().then(setAll, () => undefined); }, [source]);
  useEffect(() => { load(); const timer = window.setInterval(load, 4000); return () => window.clearInterval(timer); }, [load]);
  useDataChanged(source, ['approvals'], load);
  return all.filter((it) => !it.jake && chats?.includes(it.chatId));
}

function Ask({ ask, onAnswer }: { ask: Approval; onAnswer: (yes: boolean) => Promise<void> }) {
  const [busy, setBusy] = useState(false);
  const say = (yes: boolean) => { setBusy(true); void onAnswer(yes).finally(() => setBusy(false)); };
  return (
    <div className="jake-row" data-first data-last data-new role="group" aria-label="Jake asks">
      <div className="jake-bubble">{ask.summary}</div>
      {ask.detail && <details className="jake-card" open><summary><Icon name="quote" size={16} /><span className="jake-card-text"><strong>In full</strong></span><Icon name="chevronRight" size={14} /></summary><p className="jake-card-body jake-words">{ask.detail}</p></details>}
      <div className="jake-replies">
        <button type="button" className="jake-reply" data-main disabled={busy} onClick={() => say(true)}><Icon name="check" size={16} />Yes</button>
        <button type="button" className="jake-reply" disabled={busy} aria-label="No" title="No" onClick={() => say(false)}><Icon name="close" size={16} /></button>
      </div>
    </div>
  );
}

/** How he would put it, said like anything else he says. Their own words are in their message; a ticket's are not, so those are kept at hand. */
function Refined({ task }: { task: JakeTask['task'] }) {
  return <>
    <div className="jake-bubble jake-more"><ReplyMarkdown text={task.wanted?.refined ?? ''} /></div>
    {!task.wanted?.said && task.body && <details className="jake-card"><summary><Icon name="quote" size={16} /><span className="jake-card-text"><strong>The ticket</strong></span><Icon name="chevronRight" size={14} /></summary><p className="jake-card-body jake-words">{task.body}</p></details>}
  </>;
}

/** Something he wrote for others, as an attachment that opens in place. */
function Draft({ draft }: { draft: JakeDraft }) {
  // Mail and events are what they say, line by line.
  const plain = draft.kind === 'mail' || draft.kind === 'event';
  const lines = draft.body.split('\n').filter((it) => it.trim());
  const title = draft.kind === 'mail' ? lines.find((it) => it.startsWith('Subject: '))?.slice(9) ?? '' : draft.kind === 'event' ? lines[1] ?? '' : lines[0]?.replace(/^#+\s*|`|\*\*/g, '') ?? '';
  const state = draft.kind === 'event' ? DONE[draft.state] : SENT[draft.state];
  const link = draft.external_ref && /^https:\/\//.test(draft.external_ref) ? draft.external_ref : null;
  return (
    <details className="jake-card" open={plain && (draft.state === 'draft' || draft.state === 'failed')}>
      <summary>
        <Icon name={draft.kind === 'pr_ready' || draft.kind === 'draft_pr_early' ? 'branch' : draft.kind === 'mail' ? 'mail' : draft.kind === 'event' ? 'calendar' : 'quote'} size={16} />
        <span className="jake-card-text"><strong className="ellipsis">{title}</strong><span>{DRAFT[draft.kind] ?? 'Draft'} &middot; {state}</span></span>
        <Icon name="chevronRight" size={14} />
      </summary>
      <div className="jake-card-body">
        {plain ? <p className="jake-words">{draft.body}</p> : <ReplyMarkdown text={draft.body} />}
        {draft.error && <p className="jake-error">{draft.error}</p>}
        {link && <a className="btn sm outline" href={link} target="_blank" rel="noreferrer"><Icon name="external" size={13} />Open it</a>}
      </div>
    </details>
  );
}

/** Finds messages in all of the conversation, or lists the important ones. */
function Find({ source, onPick, onClose }: { source: Source; onPick: (it: JakeMessage) => void; onClose: () => void }) {
  const [text, setText] = useState('');
  const [starred, setStarred] = useState(false);
  const [found, setFound] = useState<JakeMessage[] | null>(null);
  const [problem, setProblem] = useState('');
  const asks = text.trim() !== '' || starred;
  useEffect(() => {
    setProblem('');
    if (!asks) { setFound(null); return undefined; }
    let live = true;
    const timer = window.setTimeout(() => {
      askJake<{ messages: JakeMessage[] }>(source, 'search', { text, starred }).then((it) => { if (live) setFound(it.messages); }, (e: Error) => { if (live) { setFound(null); setProblem(e.message); } });
    }, 160);
    return () => { live = false; window.clearTimeout(timer); };
  }, [source, text, starred, asks]);
  return (
    <div className="jake-find" onKeyDown={(e) => { if (e.key === 'Escape') { e.preventDefault(); onClose(); } }}>
      <div className="jake-find-bar">
        <Icon name="search" size={16} />
        <input type="search" autoFocus aria-label="Search messages" placeholder="Search" value={text} onChange={(e) => setText(e.target.value)} />
        <button type="button" className="icon-btn" aria-label="Important only" title="Important" aria-pressed={starred} onClick={() => setStarred(!starred)}><Icon name="star" size={17} /></button>
        <button type="button" className="icon-btn" aria-label="Close search" title="Close" onClick={onClose}><Icon name="close" size={16} /></button>
      </div>
      {problem && <LoadError what="the messages" reason={problem} recovery="Search again in a moment." compact />}
      {found?.length === 0 && <EmptyState size="inline" title={text.trim() ? 'No messages match.' : 'No important messages yet.'} reason={text.trim() ? undefined : 'Mark one with the star to keep it here.'} />}
      {found && found.length > 0 && (
        <ul aria-label="Found messages">
          {found.map((it) => (
            <li key={it.id}><button type="button" onClick={() => onPick(it)}>
              <span><strong>{it.mine ? 'You' : 'Jake'}</strong><time dateTime={it.at}>{dayName(new Date(it.at))}</time>{it.starred && <span className="jake-star"><Icon name="star" size={12} /><span className="sr-only">Important</span></span>}</span>
              <span className="ellipsis">{plain(quoteOf(it).text)}</span>
            </button></li>
          ))}
        </ul>
      )}
    </div>
  );
}

const JAKE_BOX = 'jake';
const TO_JAKE: AgentTarget = { blocked: null, add: (text, files) => { putInBox(JAKE_BOX, text, files); }, notice: () => undefined };

function Write({ kept, onSend, onWake, answering, onAnswerNot }: { /** Read from the account: no computer has what is written here yet. */ kept?: JakeState['account']; onSend: (text: string, files: File[]) => void; onWake: () => void; answering: JakeQuote | null; onAnswerNot: () => void }) {
  const [text, setText] = useState(() => { try { return sessionStorage.getItem('jake-draft') ?? ''; } catch { return ''; } });
  const [files, setFiles] = useState<File[]>(() => drafts.files(JAKE_BOX));
  useEffect(() => { drafts.setFiles(JAKE_BOX, files); }, [files]);
  const [problem, setProblem] = useState('');
  const [over, setOver] = useState(false);
  const box = useRef<HTMLTextAreaElement>(null);
  const pick = useRef<HTMLInputElement>(null);
  // The thread ends above the box and fades out behind it.
  const form = useRef<HTMLFormElement>(null);
  useLayoutEffect(() => {
    const el = form.current;
    const talk = el?.parentElement;
    if (!el || !talk || typeof ResizeObserver !== 'function') return undefined;
    const watch = new ResizeObserver(() => talk.style.setProperty('--write', `${el.offsetHeight}px`));
    watch.observe(el);
    return () => watch.disconnect();
  }, []);
  useEffect(() => { try { sessionStorage.setItem('jake-draft', text); } catch { /* private window */ } }, [text]);
  useLayoutEffect(() => {
    const el = box.current;
    if (!el || CSS.supports('field-sizing', 'content')) return;
    el.style.height = 'auto';
    el.style.height = `${el.scrollHeight}px`;
  }, [text]);
  const add = (incoming: File[]) => {
    if (!incoming.length) return;
    const { accepted, errors } = validateAttachmentFiles(files, incoming);
    setProblem(errors.join(' '));
    setFiles([...files, ...uniqueNames(files, accepted)]);
  };
  // An area of a picture, sent here from its popup.
  useEffect(() => {
    const take = (event: Event) => {
      const detail = (event as CustomEvent<ComposerHandoff>).detail;
      if (detail?.key !== JAKE_BOX || detail.result) return;
      setText((now) => insertQuote(now, detail.text).text);
      add(detail.files);
      box.current?.focus();
      detail.result = Promise.resolve(true);
    };
    window.addEventListener(COMPOSER_HANDOFF, take);
    return () => window.removeEventListener(COMPOSER_HANDOFF, take);
  });
  const ready = Boolean(text.trim() || files.length);
  const send = () => { if (!ready) return; onSend(text.trim(), files); setText(''); setFiles([]); setProblem(''); sentFrom(box.current); };
  return (
    <form ref={form} className="jake-write" data-over={over || undefined} onSubmit={(e) => { e.preventDefault(); send(); }}
      onDragOver={(e) => { if (e.dataTransfer.types.includes('Files')) { e.preventDefault(); setOver(true); } }} onDragLeave={() => setOver(false)}
      onDrop={(e) => { e.preventDefault(); setOver(false); add(Array.from(e.dataTransfer.files)); }}>
      {kept && <p className="jake-kept" role="status">{kept.note ?? 'From your account. What you write waits for his computer.'}</p>}
      {answering && <div className="jake-answering"><Quoted quote={answering} /><button type="button" className="icon-btn" aria-label="Do not reply to this message" onClick={onAnswerNot}><Icon name="close" size={14} /></button></div>}
      {files.length > 0 && <ul className="attachments" aria-label="Attached files">{files.map((f) => <li key={f.name} className="attachment"><AttachmentThumb file={f} /><span className="ellipsis">{f.name}</span><button type="button" className="icon-btn" aria-label={`Remove ${f.name}`} onClick={() => setFiles(files.filter((it) => it !== f))}><Icon name="close" size={13} /></button></li>)}</ul>}
      {problem && <p className="jake-error" role="alert">{problem}</p>}
      <div className="jake-write-line">
        <input ref={pick} type="file" multiple hidden onChange={(e) => { add(Array.from(e.target.files ?? [])); e.target.value = ''; }} />
        <button type="button" className="jake-attach" aria-label="Attach files" title="Attach files" onClick={() => pick.current?.click()}><Icon name="attach" size={18} /></button>
        <textarea id="jake-text" ref={box} rows={1} value={text} placeholder="Message Jake" aria-label="Message Jake" enterKeyHint="send" onFocus={onWake} onChange={(e) => setText(e.target.value)}
          onPaste={(e) => { const pasted = Array.from(e.clipboardData.files); if (pasted.length) { e.preventDefault(); add(pasted); } }}
          onKeyDown={(e) => {
            if (e.key === 'Escape' && answering) { e.preventDefault(); onAnswerNot(); }
            if (e.key === 'Enter' && !e.shiftKey && !e.nativeEvent.isComposing) { e.preventDefault(); send(); }
          }} />
        <button type="submit" className="jake-send" aria-label="Send" disabled={!ready}><Icon name="send" size={18} /></button>
      </div>
    </form>
  );
}

type Run = (key: string, op: string, more: Record<string, unknown>) => Promise<void>;

/** Behind his name: what he works on, will remind of, keeps and remembers. */
function About({ source, state, run, onTick, busy, onClose, onCleared, onOpenSettings }: { source: Source; state: JakeState | null; run: Run; onTick: (id: number, done: boolean) => void; busy: string; onClose: () => void; onCleared: () => void; onOpenSettings: () => void }) {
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
  // Without a computer, only what can wait for one is offered.
  const { settings, reminders, usage_today: used, account: kept } = state;
  const open = openTasks(state.tasks);
  const lists = [...new Set(state.lists.map((it) => it.list))].map((name): [string, JakeListItem[]] => [name, state.lists.filter((it) => it.list === name)]);
  return (
    <aside className="jake-about" id="jake-about" aria-label="About Jake">
      <div className="jake-about-head"><h2 ref={head} tabIndex={-1}>Jake</h2><button type="button" data-back className="icon-btn" aria-label="Close" onClick={onClose}><Icon name="close" size={16} /></button></div>
      {!kept && <div className="jake-toggle">
        <span><strong>Take on tickets</strong><span>{settings.enabled ? settings.paused ? 'Paused. He starts nothing new.' : 'He watches the sources you chose.' : 'Off. You can still text him.'}</span></span>
        <Switch label="Take on tickets" on={settings.enabled} disabled={busy === 'enabled'} onChange={(enabled) => void run('enabled', 'settings', { settings: { enabled } })} />
      </div>}
      {!kept && settings.enabled && <button type="button" className="btn outline" disabled={busy === 'paused'} onClick={() => void run('paused', 'settings', { settings: { paused: !settings.paused } })}>{settings.paused ? 'Go on' : 'Pause'}</button>}
      <Part title="Working on" none="Nothing at the moment." empty={open.length === 0}>
        {open.map((it) => (
          <li key={it.task.id}>
            <span className="jake-item"><strong>{taskName(it)}</strong><span>{it.asked ? 'Your answer waits for his computer' : taskWords(it)}</span></span>
            {['queued', 'running', 'waiting'].includes(it.task.status) && !it.asked && <button type="button" className="icon-btn" disabled={busy === it.task.id} aria-label={`Stop ${taskName(it)}`} title="Stop" onClick={() => void run(it.task.id, 'cancel', { task: it.task.id })}><Icon name="stop" size={14} /></button>}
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
              <button type="button" className="icon-btn danger" aria-label={`Remove ${it.text}`} title="Remove" onClick={() => void run(`l${it.id}`, 'tick', { id: it.id })}><Icon name="trash" size={15} /></button>
            </li>
          ))}
        </Part>
      ))}
      <Memory source={source} fixed={Boolean(kept)} />
      {used && <p className="jake-used">{used.input_tokens + used.output_tokens === 0 ? 'No tokens used today.' : `Used today: ${compact(used.input_tokens + used.output_tokens)} tokens${used.cost_usd === null ? ', cost not known' : `, about ${money(used.cost_usd, 'exact')} at API prices`}.`}</p>}
      <div className="jake-about-foot">
        <button type="button" className="btn outline" onClick={onOpenSettings}><Icon name="settings" size={15} />Jake&rsquo;s settings</button>
        {!kept && <ClearChat source={source} className="btn outline" onDone={onCleared} />}
      </div>
    </aside>
  );
}

function Part({ title, none, empty, children }: { title: string; none?: ReactNode; empty: boolean; children: ReactNode }) {
  return <section className="jake-part"><h3>{title}</h3>{empty ? <p>{none}</p> : <ul>{children}</ul>}</section>;
}

/** What he remembers about the person: a text of theirs, to read and change. */
function Memory({ source, fixed }: { source: Source; /** Only to read. */ fixed: boolean }) {
  const [saved, setSaved] = useState<string | null>(null);
  const [text, setText] = useState('');
  const [note, setNote] = useState('');
  const toast = useTransientNotice();
  const [, say] = toast;
  useEffect(() => {
    let live = true;
    askJake<{ text: string }>(source, 'memory').then((it) => { if (live) { setSaved(it.text); setText(it.text); } }, (e: Error) => { if (live) setNote(e.message); });
    return () => { live = false; };
  }, [source, fixed]);
  const save = async () => {
    try { const it = await askJake<{ text: string }>(source, 'memory', { text }); setSaved(it.text); setNote(''); say('Saved.'); } catch (e) { setNote((e as Error).message); }
  };
  return (
    <section className="jake-part">
      <h3>What he knows about you</h3>
      <textarea className="jake-memory" aria-label="What Jake knows about you" value={text} disabled={saved === null} readOnly={fixed} placeholder={saved === null ? undefined : fixed ? 'Nothing yet.' : 'Nothing yet. Tell him, or write it here.'} onChange={(e) => { setText(e.target.value); setNote(''); }} />
      <div className="jake-memory-foot">{note && <span role="alert">{note}</span>}<Toast of={toast} />{saved !== null && text !== saved && <button type="button" className="btn sm primary" onClick={() => void save()}>Save</button>}</div>
    </section>
  );
}
