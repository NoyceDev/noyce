// The pull request tab: a workspace pane (`pr:<number>`) that reads one pull request from its
// forge (GitHub, GitLab or Bitbucket) through the daemon's `pr_review_*` commands. Conversation
// shows the description, review threads (reply, resolve, send to the agent) and the timeline;
// Files reuses the diff pane for the pull request diff; Checks lists CI with failing logs.
// `pr:new` is the create form for the chat's branch; once created it becomes `pr:<number>`.
import { useCallback, useEffect, useMemo, useRef, useState, type CSSProperties, type ReactNode } from 'react';
import { useKept } from '../data/kept';
import { EmptyState, StatusBadge } from './Primitives';
import type { Change, Chat, Source } from '../data/source';
import { revealActiveTab } from './tabStrip';
import { DiffView } from './DiffView';
import { Icon } from './Icon';
import { ago } from './format';
import { checkStateBadge, formatDuration, type DraftProposal, type PrCheck } from './pr-loop-helpers';
import { authorshipText, type Authorship } from './git-actions';
import { Select, SelectOption } from './Select';
import { forgeLabels } from '../shell/forge';
import {
  buildFeedbackPrompt,
  buildThreadsPrompt,
  changesFromPrDiff,
  checksSummary,
  forgeWords,
  prStateBadge,
  reviewStateLabel,
  threadCounts,
  threadLocation,
  threadsByFile,
  timeline,
  type Availability,
  type PrAction,
  type PrGlanceData,
  type PrView,
  type ReviewThread,
} from './pr-review';
import { LoadError, SkRows } from './Skeleton';
import { renderPrMarkdown } from './pr-markdown';

type Tab = 'conversation' | 'files' | 'checks';
type LogState = { loading: boolean; text?: string; error?: string };

const reason = (cause: unknown, fallback: string) => (cause instanceof Error && cause.message ? cause.message : fallback);

/** One line of a diff hunk, coloured by its first character. */
function Hunk({ text }: { text: string }) {
  if (!text.trim()) return null;
  return (
    <pre className="pr-hunk" aria-label="Diff hunk">
      {text.split('\n').map((line, i) => (
        <span key={i} className={line.startsWith('@@') ? 'pr-hunk-head' : line.startsWith('+') ? 'pr-hunk-add' : line.startsWith('-') ? 'pr-hunk-del' : undefined}>
          {line || ' '}{'\n'}
        </span>
      ))}
    </pre>
  );
}

/** A button that is off with a visible reason when the forge or your access does not allow it. */
function ActionButton({ can, busy, onClick, className = 'btn sm', children }: { can: Availability; busy: boolean; onClick: () => void; className?: string; children: ReactNode }) {
  return (
    <button type="button" className={className} disabled={busy || !can.available} title={can.available ? undefined : can.reason ?? undefined} onClick={onClick}>
      {children}
    </button>
  );
}

type PaneProps = {
  source: Source;
  chat: Chat;
  paneId: string;
  position?: CSSProperties;
  layoutControl?: ReactNode;
  onClose: () => void;
  onSendToAgent?: (prompt: string) => Promise<boolean>;
  onToast: (message: string) => void;
};

/** A pull request tab: one pull request, or (`new`) the form that opens one for this branch. */
export function PrTab({ number, onCreated, ...rest }: PaneProps & { number: number | 'new'; onCreated: (n: number) => void }) {
  return number === 'new' ? <PrCreate {...rest} onCreated={onCreated} /> : <PrDetail {...rest} number={number} />;
}

type Watch = { watch: boolean; autoFix: boolean; sent: string[] };
const checkKey = (c: PrCheck) => `${c.name}:${c.run_id ?? ''}`;

function PrDetail({
  source,
  chat,
  number,
  paneId,
  position,
  layoutControl,
  onClose,
  onSendToAgent,
  onToast,
}: {
  source: Source;
  chat: Chat;
  number: number;
  paneId: string;
  position?: CSSProperties;
  layoutControl?: ReactNode;
  onClose: () => void;
  /** Sends a prompt to this chat's agent; false when it did not go. */
  onSendToAgent?: (prompt: string) => Promise<boolean>;
  onToast: (message: string) => void;
}) {
  const session = chat.id;
  const [view, setView] = useKept<PrView | null>(source, `pr ${session} ${number}`, null);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState('');
  const [tab, setTab] = useState<Tab>('conversation');
  const [busy, setBusy] = useState<string | null>(null);
  const [actionError, setActionError] = useState('');
  const [composer, setComposer] = useState('');
  const [replyFor, setReplyFor] = useState<string | null>(null);
  const [replyText, setReplyText] = useState('');
  const [selected, setSelected] = useState<Record<string, boolean>>({});
  const [showResolved, setShowResolved] = useState(false);
  const [confirm, setConfirm] = useState<'merge' | 'close' | null>(null);
  const [files, setFiles] = useState<Change[] | null>(null);
  const [diffLoading, setDiffLoading] = useState(false);
  const [diffError, setDiffError] = useState('');
  const [diffTruncated, setDiffTruncated] = useState(false);
  const [activeFile, setActiveFile] = useState<string | null>(null);
  const [logs, setLogs] = useState<Record<string, LogState>>({});
  const [focusThread, setFocusThread] = useState<string | null>(null);
  // Watching CI (moved here from the Overview): re-read while this tab is open, and optionally send
  // failures that appear after you turn it on. Kept per chat and pull request on this computer.
  const watchKey = `noyce-pr-watch:${chat.id}:${number}`;
  const [watch, setWatchState] = useState<Watch>(() => {
    try { const saved = JSON.parse(localStorage.getItem(watchKey) || 'null'); if (saved && typeof saved.watch === 'boolean') return { watch: saved.watch, autoFix: saved.autoFix === true, sent: Array.isArray(saved.sent) ? saved.sent.slice(-200) : [] }; } catch { /* Defaults below. */ }
    return { watch: false, autoFix: false, sent: [] };
  });
  const setWatch = (next: Watch) => {
    setWatchState(next);
    try { localStorage.setItem(watchKey, JSON.stringify(next)); } catch { /* Watching still works for this visit. */ }
  };
  // The pull request diff is not this chat's working diff: its line-comment drafts
  // belong to the chat's own changes, so the diff pane here sees none of them.
  const diffSource = useMemo(() => {
    const scoped = Object.create(source) as Source;
    scoped.command = (request, replyType, timeout) => request.type === 'review_drafts'
      ? Promise.resolve({ type: 'review_drafts', session_id: session, comments: [] })
      : source.command(request, replyType, timeout);
    return scoped;
  }, [source, session]);
  const alive = useRef(true);
  // Set again on mount: React's development double mount runs the cleanup once in between.
  useEffect(() => { alive.current = true; return () => { alive.current = false; }; }, []);

  // Reads overlap (the watch timer, Retry, a write's re-read): only the newest one lands.
  const generation = useRef(0);
  const load = useCallback(async () => {
    const mine = ++generation.current;
    const latest = () => alive.current && mine === generation.current;
    setLoading(true);
    setLoadError('');
    try {
      const reply = await source.command({ type: 'pr_review_view', session_id: session, number }, 'pr_review_view', 45000);
      if (!latest()) return;
      setView(reply.pr as PrView);
    } catch (cause) {
      if (latest()) setLoadError(reason(cause, 'Noyce did not answer. Check that it is running, then select Retry.'));
    } finally {
      if (latest()) setLoading(false);
    }
  }, [source, session, number, setView]);

  useEffect(() => { void load(); }, [load]);

  const loadDiff = useCallback(async () => {
    setDiffLoading(true);
    setDiffError('');
    try {
      const reply = await source.command({ type: 'pr_review_diff', session_id: session, number }, 'pr_review_diff', 60000);
      if (!alive.current) return;
      const rows = changesFromPrDiff(typeof reply.diff === 'string' ? reply.diff : '');
      setFiles(rows);
      setDiffTruncated(reply.truncated === true);
      setActiveFile((current) => current && rows.some((r) => r.file === current) ? current : rows[0]?.file ?? null);
    } catch (cause) {
      if (alive.current) setDiffError(reason(cause, 'Noyce did not answer. Check that it is running, then select Retry.'));
    } finally {
      if (alive.current) setDiffLoading(false);
    }
  }, [source, session, number]);

  useEffect(() => {
    if (tab === 'files' && files === null && !diffLoading && !diffError) void loadDiff();
  }, [tab, files, diffLoading, diffError, loadDiff]);

  // A thread picked from the Files tab scrolls into view under Conversation.
  useEffect(() => {
    if (tab !== 'conversation' || !focusThread) return;
    const el = document.getElementById(`pr-thread-${paneId}-${focusThread}`);
    el?.scrollIntoView({ block: 'center' });
    el?.focus({ preventScroll: true });
    setFocusThread(null);
  }, [tab, focusThread, paneId]);

  const w = forgeWords(view?.forge);
  const label = `${w.short} ${w.prefix}${number}`;

  useEffect(() => {
    if (!watch.watch) return;
    const id = window.setInterval(() => { if (document.visibilityState === 'visible') void load(); }, 45000);
    return () => window.clearInterval(id);
  }, [watch.watch, load]);

  /** Runs one write against the forge, then reads the pull request again so the tab shows what is true. */
  const run = async (key: string, request: Record<string, unknown>, replyType = 'pr_review_ack', timeout = 45000): Promise<boolean> => {
    setBusy(key);
    setActionError('');
    try {
      const reply = await source.command({ session_id: session, number, ...request }, replyType, timeout);
      onToast(typeof reply.message === 'string' ? reply.message : 'Done.');
      await load();
      return true;
    } catch (cause) {
      setActionError(reason(cause, 'Noyce did not answer, so nothing was changed. Check that it is running, then try again.'));
      return false;
    } finally {
      if (alive.current) setBusy(null);
    }
  };

  const act = async (action: PrAction, body = '') => {
    const ok = await run(action, { type: 'pr_review_action', action, body });
    if (ok && (action === 'comment' || action === 'approve' || action === 'request_changes')) setComposer('');
  };

  const sendReply = async (thread: ReviewThread) => {
    if (!replyText.trim()) return;
    const ok = await run(`reply:${thread.id}`, { type: 'pr_review_reply', thread_id: thread.id, body: replyText });
    if (ok) { setReplyFor(null); setReplyText(''); }
  };

  const merge = async () => {
    setConfirm(null);
    // The Git pane's merge: GitHub through gh, Bitbucket through its API.
    await run('merge', { type: 'git_merge_pr', pr_number: number }, 'git_action_ack', 120000);
  };

  const send = async (prompt: string, what: string): Promise<boolean> => {
    if (!onSendToAgent) return false;
    setBusy('send');
    try {
      const ok = await onSendToAgent(prompt);
      if (ok) onToast(`Sent ${what} to the agent.`);
      return ok;
    } finally {
      if (alive.current) setBusy(null);
    }
  };

  const threads = useMemo(() => view?.threads ?? [], [view]);
  const counts = threadCounts(threads);
  const shownThreads = threads.filter((t) => showResolved || !t.is_resolved);
  const chosen = threads.filter((t) => selected[t.id]);

  const sendThreads = async (list: ReviewThread[]) => {
    if (!view || !list.length) return;
    const ok = await send(buildThreadsPrompt({ forge: view.forge, number, branch: view.head_branch, threads: list }), list.length === 1 ? '1 review thread' : `${list.length} review threads`);
    if (ok) setSelected({});
  };

  const fetchLog = async (check: PrCheck): Promise<string | null> => {
    const id = check.run_id;
    if (!id) return null;
    setLogs((all) => ({ ...all, [id]: { loading: true } }));
    try {
      const reply = await source.command({ type: 'pr_review_check_log', session_id: session, number, job_id: id }, 'pr_review_check_log', 60000);
      const text = typeof reply.log === 'string' ? reply.log : '';
      setLogs((all) => ({ ...all, [id]: { loading: false, text } }));
      return text;
    } catch (cause) {
      setLogs((all) => ({ ...all, [id]: { loading: false, error: reason(cause, 'Noyce did not answer. Try again.') } }));
      return null;
    }
  };

  const sendFailingChecks = async () => {
    if (!view) return;
    await sendChecks(view.checks.filter((c) => c.state === 'failed'));
  };

  const sendChecks = async (failing: PrCheck[]) => {
    if (!view || !failing.length) return;
    const found: Record<string, string> = {};
    if (view.capabilities.failing_logs.available) {
      for (const check of failing) {
        const known = check.run_id ? logs[check.run_id]?.text : undefined;
        const text = known ?? await fetchLog(check);
        if (text) found[check.name] = text;
      }
    }
    await send(
      buildFeedbackPrompt({ forge: view.forge, number, branch: view.head_branch, threads: [], reviews: [], checks: failing, logs: found }),
      failing.length === 1 ? '1 failing check' : `${failing.length} failing checks`,
    );
  };

  // Sends checks that failed since auto-send was turned on, once each.
  const autoSending = useRef(false);
  useEffect(() => {
    if (!view || !watch.watch || !watch.autoFix || !onSendToAgent || autoSending.current) return;
    const fresh = view.checks.filter((c) => c.state === 'failed' && !watch.sent.includes(checkKey(c)));
    if (!fresh.length) return;
    autoSending.current = true;
    const next = { ...watch, sent: [...watch.sent, ...fresh.map(checkKey)].slice(-200) };
    setWatch(next);
    void sendChecks(fresh).finally(() => { autoSending.current = false; });
  }, [view, watch]); // eslint-disable-line react-hooks/exhaustive-deps

  const toggleAutoFix = (on: boolean) => {
    // Turning it on marks today's failures as seen: only new failures go to the agent.
    const seen = on && view ? view.checks.filter((c) => c.state === 'failed').map(checkKey) : [];
    setWatch({ ...watch, autoFix: on, sent: [...watch.sent, ...seen].slice(-200) });
  };

  const section = (body: ReactNode) => (
    <section className="panel pr-tab" data-pane={paneId} style={position} aria-label={`Pull request ${number}`}>
      <header className="diff-head pr-tab-head">
        {layoutControl}
        <span className="grow ellipsis pr-tab-title" title={view?.title}>
          <b>{label}</b> {view?.title && <span>{view.title}</span>}
        </span>
        <button type="button" className="icon-btn" aria-label={`Refresh ${label}`} title="Read the pull request again" disabled={loading} onClick={() => void load()}><Icon name="refresh" size={16} /></button>
        {view?.url && <a className="icon-btn" href={view.url} target="_blank" rel="noopener noreferrer" aria-label={`Open on ${w.site}`} title={`Open on ${w.site}`}><Icon name="external" size={16} /></a>}
        <button type="button" className="icon-btn" aria-label="Close pull request tab" title="Close tab" onClick={onClose}><Icon name="close" size={16} /></button>
      </header>
      {body}
    </section>
  );

  if (!view) {
    return section(
      <div className="pr-tab-body">
        {loadError ? (
          <LoadError what={label} title={`Could not read ${label}`} reason={loadError} retryLabel={loading ? 'Retrying...' : 'Retry'} onRetry={() => void load()} />
        ) : <div className="sk-wrap" aria-label={`Loading ${label}`}><SkRows n={6} icon={false} /></div>}
      </div>,
    );
  }

  const state = prStateBadge(view);
  const checks = checksSummary(view.checks);
  const open = view.state === 'OPEN';
  const caps = view.capabilities;
  const working = busy !== null;
  const offReasons = [
    open && (view.is_draft ? !caps.ready.available && ['Mark ready', caps.ready.reason] : !caps.draft.available && ['Convert to draft', caps.draft.reason]),
    open && !caps.merge.available && ['Merge', caps.merge.reason],
    open && !caps.close.available && ['Close', caps.close.reason],
    view.state === 'CLOSED' && !caps.reopen.available && ['Reopen', caps.reopen.reason],
  ].filter((item): item is [string, string] => Array.isArray(item) && Boolean(item[1]));
  const fileThreads = threadsByFile(threads);
  const active = files?.find((f) => f.file === activeFile) ?? null;
  const activeThreads = active ? threads.filter((t) => t.path === active.file && !t.is_resolved) : [];
  const failing = view.checks.filter((c) => c.state === 'failed');

  return section(
    <>
      <div className="pr-tab-summary">
        <div className="pr-tab-meta">
          <StatusBadge tone={state.tone === 'merged' ? 'ok' : state.tone === 'ok' || state.tone === 'warn' || state.tone === 'danger' || state.tone === 'muted' ? state.tone : 'neutral'}>{state.label}</StatusBadge>
          <span className="op-port-tag" title={`${view.head_branch} into ${view.base_branch}`}>{view.head_branch} -&gt; {view.base_branch}</span>
          {view.author && <span className="faint small">by @{view.author}</span>}
          <button type="button" className="pr-checks-btn" onClick={() => setTab('checks')} title="Show checks">
            <span className={`op-status ${checks.tone === 'ok' || checks.tone === 'warn' || checks.tone === 'danger' ? checks.tone : 'muted'}`}><span className="op-dot" aria-hidden="true" />{checks.label}</span>
          </button>
          {view.review_decision && <StatusBadge>{reviewStateLabel(view.review_decision)}</StatusBadge>}
          {view.mergeable === 'CONFLICTING' && <StatusBadge tone="danger" title={`Resolve the conflicts with ${view.base_branch} before merging`}>Has conflicts</StatusBadge>}
        </div>
        {(open || view.state === 'CLOSED') && (
          <div className="pr-tab-actions" role="group" aria-label="Pull request actions">
            {open && (view.is_draft
              ? <ActionButton can={caps.ready} busy={working} className="btn sm outline" onClick={() => void act('ready')}>{busy === 'ready' ? 'Marking ready...' : 'Mark ready for review'}</ActionButton>
              : <ActionButton can={caps.draft} busy={working} className="btn sm outline" onClick={() => void act('draft')}>{busy === 'draft' ? 'Converting...' : 'Convert to draft'}</ActionButton>)}
            {open && <ActionButton can={caps.merge} busy={working} className={`btn sm${checks.tone === 'ok' || checks.tone === 'muted' ? ' primary' : ' outline'}`} onClick={() => setConfirm('merge')}>{busy === 'merge' ? 'Merging...' : 'Merge'}</ActionButton>}
            {open && <ActionButton can={caps.close} busy={working} className="btn sm danger" onClick={() => setConfirm('close')}>{busy === 'close' ? 'Closing...' : view.forge === 'bitbucket' ? 'Decline' : 'Close'}</ActionButton>}
            {view.state === 'CLOSED' && <ActionButton can={caps.reopen} busy={working} className="btn sm outline" onClick={() => void act('reopen')}>{busy === 'reopen' ? 'Reopening...' : 'Reopen'}</ActionButton>}
          </div>
        )}
        {offReasons.length > 0 && (
          <ul className="pr-tab-reasons small faint" aria-label="Why some actions are off">
            {offReasons.map(([what, why]) => <li key={what}><b>{what}:</b> {why}</li>)}
          </ul>
        )}
        {confirm && (
          <div className="op-attention-bar pr-tab-confirm" role="alertdialog" aria-label={confirm === 'merge' ? 'Confirm merge' : 'Confirm close'}>
            <span className="op-attention-msg">
              {confirm === 'merge'
                ? `Merge ${label} into ${view.base_branch}? This uses a merge commit and cannot be undone from Noyce.`
                : view.forge === 'bitbucket'
                  ? `Decline ${label}? Bitbucket cannot reopen a declined pull request.`
                  : `Close ${label} without merging? You can reopen it later.`}
            </span>
            <div className="op-attention-actions">
              <button type="button" className={`btn sm ${confirm === 'merge' ? 'primary' : 'danger-solid'}`} disabled={working} onClick={() => void (confirm === 'merge' ? merge() : (setConfirm(null), act('close')))}>
                {confirm === 'merge' ? 'Merge' : view.forge === 'bitbucket' ? 'Decline' : 'Close'}
              </button>
              <button type="button" className="btn sm ghost" onClick={() => setConfirm(null)}>Cancel</button>
            </div>
          </div>
        )}
        {actionError && <p className="error small pr-tab-error" role="alert">{actionError}</p>}
        {view.notes.map((note) => <p key={note} className="small faint pr-tab-note" role="note">{note}</p>)}
      </div>

      <div className="pr-tab-bar">
        <div className="op-seg" ref={(el) => revealActiveTab(el, tab)} role="tablist" aria-label={`${label} sections`}>
          {([
            ['conversation', 'Conversation', counts.open ? `${counts.open}` : '', counts.open > 0],
            ['files', 'Files', files ? String(files.length) : '', false],
            ['checks', 'Checks', view.checks.length ? (checks.failing ? `${checks.failing} failing` : String(view.checks.length)) : '', Boolean(checks.failing)],
          ] as const).map(([id, name, extra, warn]) => (
            <button key={id} type="button" role="tab" id={`${paneId}-tab-${id}`} aria-selected={tab === id} aria-controls={`${paneId}-panel-${id}`} className="op-seg-btn" onClick={() => setTab(id)}>
              {name}{extra && <span className={`op-count${warn ? ' warn' : ''}`}>{extra}</span>}
            </button>
          ))}
        </div>
      </div>

      {tab === 'conversation' && (
        <div className="pr-tab-body" role="tabpanel" id={`${paneId}-panel-conversation`} aria-labelledby={`${paneId}-tab-conversation`}>
          <article className="pr-tab-card">
            <div className="pr-tab-card-head"><b>@{view.author || 'unknown'}</b> <span className="faint">opened this {w.noun}</span></div>
            {view.body.trim() ? <div className="pr-tab-text md" dangerouslySetInnerHTML={{ __html: renderPrMarkdown(view.body) }} /> : <p className="faint small">No description.</p>}
          </article>

          <div className="pr-tab-section-head">
            <h3 className="ov-label grow">Review threads · {counts.open} open{counts.resolved ? ` · ${counts.resolved} resolved` : ''}</h3>
            {counts.resolved > 0 && (
              <label className="check-item small"><input className="control-check" type="checkbox" checked={showResolved} onChange={(e) => setShowResolved(e.target.checked)} /> Show resolved</label>
            )}
            {onSendToAgent && threads.length > 0 && (
              <button type="button" className="btn sm primary" disabled={working || chosen.length === 0} title="Sends file, line, diff hunk and comments, marked as text written by other people" onClick={() => void sendThreads(chosen)}>
                {busy === 'send' ? 'Sending...' : chosen.length ? `Send ${chosen.length} to agent` : 'Send selected to agent'}
              </button>
            )}
          </div>
          {threads.length === 0 && <EmptyState size="inline" title={`No review threads on this ${w.noun} yet.`} />}
          {threads.length > 0 && shownThreads.length === 0 && <p className="small faint">Every thread is resolved. Select Show resolved to read them.</p>}
          {shownThreads.map((t) => (
            <article key={t.id} id={`pr-thread-${paneId}-${t.id}`} tabIndex={-1} className={`pr-thread${t.is_resolved ? ' is-resolved' : ''}`} aria-label={`Thread on ${threadLocation(t)}`}>
              <div className="pr-thread-head">
                {onSendToAgent && <input className="control-check" type="checkbox" aria-label={`Select thread on ${threadLocation(t)}`} checked={Boolean(selected[t.id])} onChange={(e) => setSelected((all) => ({ ...all, [t.id]: e.target.checked }))} />}
                <span className="mono grow ellipsis pr-thread-loc" title={threadLocation(t)}>{threadLocation(t)}</span>
                {t.is_outdated && <span className="badge-pill" title="The code changed after this comment">Outdated</span>}
                {t.is_resolved && <span className="badge-pill ok icon-badge" title="Resolved"><Icon name="check" size={13} /><span className="sr-only">Resolved</span></span>}
              </div>
              <Hunk text={t.diff_hunk} />
              <ul className="pr-thread-comments">
                {t.comments.map((c) => (
                  <li key={c.id}>
                    <div className="pr-tab-card-head"><b>@{c.author}</b>{c.created_at && <span className="faint"> · {ago(c.created_at)}</span>}</div>
                    <p className="pr-tab-text">{c.body}</p>
                  </li>
                ))}
              </ul>
              {replyFor === t.id ? (
                <form className="pr-thread-reply" onSubmit={(e) => { e.preventDefault(); void sendReply(t); }}>
                  <textarea rows={3} value={replyText} autoFocus aria-label="Reply" placeholder={`Reply on ${w.site}. Everyone on the ${w.noun} can read it.`} onChange={(e) => setReplyText(e.target.value)}
                    onKeyDown={(e) => { if (e.key === 'Escape') { setReplyFor(null); setReplyText(''); } }} />
                  <div className="row-actions">
                    <button type="submit" className="btn sm primary" disabled={working || !replyText.trim()}>{busy === `reply:${t.id}` ? 'Posting...' : 'Post reply'}</button>
                    <button type="button" className="btn sm" onClick={() => { setReplyFor(null); setReplyText(''); }}>Cancel</button>
                  </div>
                </form>
              ) : (
                <div className="row-actions pr-thread-actions">
                  <button type="button" className="btn sm" disabled={working || !t.can_reply} title={t.can_reply ? undefined : `Your ${w.site} account cannot reply to this thread.`} onClick={() => { setReplyFor(t.id); setReplyText(''); }}>Reply</button>
                  <button type="button" className="btn sm" disabled={working || !t.can_resolve} title={t.can_resolve ? undefined : t.resolve_note ?? undefined}
                    onClick={() => void run(`resolve:${t.id}`, { type: 'pr_review_resolve', thread_id: t.id, resolved: !t.is_resolved })}>
                    {busy === `resolve:${t.id}` ? 'Saving...' : t.is_resolved ? 'Reopen thread' : 'Resolve'}
                  </button>
                  {onSendToAgent && <button type="button" className="btn sm ghost" disabled={working} onClick={() => void sendThreads([t])}>Send to agent</button>}
                  {!t.can_resolve && t.resolve_note && <span className="small faint">{t.resolve_note}</span>}
                </div>
              )}
            </article>
          ))}

          <h3 className="ov-label pr-tab-section-head">Activity</h3>
          {timeline(view).length === 0 && <EmptyState size="inline" title="No reviews or comments yet." />}
          <ul className="pr-timeline">
            {timeline(view).map((item) => item.kind === 'review' ? (
              <li key={`r-${item.review.id}`} className="pr-tab-card">
                <div className="pr-tab-card-head">
                  <b>@{item.review.author}</b> <span className={`badge-pill ${item.review.state === 'APPROVED' ? 'ok' : item.review.state === 'CHANGES_REQUESTED' ? 'danger' : ''}`}>{reviewStateLabel(item.review.state)}</span>
                  {item.at && <span className="faint"> · {ago(item.at)}</span>}
                </div>
                {item.review.body.trim() && <p className="pr-tab-text">{item.review.body}</p>}
              </li>
            ) : (
              <li key={`c-${item.comment.id}`} className="pr-tab-card">
                <div className="pr-tab-card-head"><b>@{item.comment.author}</b> <span className="faint">commented{item.at ? ` · ${ago(item.at)}` : ''}</span></div>
                <p className="pr-tab-text">{item.comment.body}</p>
              </li>
            ))}
          </ul>

          <form className="pr-composer" onSubmit={(e) => { e.preventDefault(); void act('comment', composer); }}>
            <label className="ov-label" htmlFor={`${paneId}-composer`}>Review</label>
            <textarea id={`${paneId}-composer`} rows={4} value={composer} placeholder={`Write a comment or review. It is posted on ${w.site} under your account.`} onChange={(e) => setComposer(e.target.value)} />
            <div className="row-actions">
              <ActionButton can={composer.trim() ? caps.comment : { available: false, reason: 'Write a comment first.' }} busy={working} className="btn sm" onClick={() => void act('comment', composer)}>{busy === 'comment' ? 'Posting...' : 'Comment'}</ActionButton>
              <ActionButton can={caps.approve} busy={working} className="btn sm primary" onClick={() => void act('approve', composer)}>{busy === 'approve' ? 'Approving...' : 'Approve'}</ActionButton>
              <ActionButton can={composer.trim() || !caps.request_changes.available ? caps.request_changes : { available: false, reason: 'Write what needs to change first.' }} busy={working} className="btn sm danger" onClick={() => void act('request_changes', composer)}>
                {busy === 'request_changes' ? 'Sending...' : 'Request changes'}
              </ActionButton>
            </div>
            {[['Approve', caps.approve], ['Request changes', caps.request_changes]].filter(([, can]) => !(can as Availability).available).map(([what, can]) => (
              <p key={what as string} className="small faint"><b>{what as string}:</b> {(can as Availability).reason}</p>
            ))}
          </form>
        </div>
      )}

      {tab === 'files' && (
        <div className="pr-tab-files" role="tabpanel" id={`${paneId}-panel-files`} aria-labelledby={`${paneId}-tab-files`}>
          {diffError ? (
            <div className="pr-tab-body">
              <LoadError what={`the diff of ${label}`} title={`Could not read the diff of ${label}`} reason={diffError} retryLabel={diffLoading ? 'Retrying...' : 'Retry'} onRetry={() => void loadDiff()} />
            </div>
          ) : files === null ? (
            <div className="sk-wrap pr-tab-body" aria-label="Loading the diff"><SkRows n={5} /></div>
          ) : files.length === 0 ? (
            <p className="small faint pr-tab-body">This {w.noun} changes no files.</p>
          ) : (
            <>
              <nav className="pr-file-list" aria-label="Changed files">
                {diffTruncated && <p className="small faint" role="note">The diff is too large to show whole. Later files are left out; open the {w.noun} on {w.site} to read them.</p>}
                {files.map((f) => (
                  <button key={f.file} type="button" className={`pr-file${f.file === activeFile ? ' is-active' : ''}`} aria-current={f.file === activeFile ? 'true' : undefined} title={f.git?.oldPath ? `${f.git.oldPath} -> ${f.file}` : f.file} onClick={() => setActiveFile(f.file)}>
                    <span className="grow ellipsis">{f.file}</span>
                    {fileThreads.get(f.file) && <span className="badge-pill warn" title="Open review threads">{fileThreads.get(f.file)}</span>}
                    <span className="add">+{f.added}</span><span className="del">-{f.removed}</span>
                  </button>
                ))}
              </nav>
              <div className="pr-file-diff">
                {activeThreads.length > 0 && (
                  <div className="pr-file-threads" role="note">
                    <span className="small"><b>{activeThreads.length}</b> open {activeThreads.length === 1 ? 'thread' : 'threads'} in this file:</span>
                    {activeThreads.map((t) => (
                      <button key={t.id} type="button" className="btn ghost sm" onClick={() => { setFocusThread(t.id); setTab('conversation'); }}>
                        Line {t.line ?? t.original_line ?? '?'}: @{t.comments[0]?.author ?? 'unknown'}
                      </button>
                    ))}
                  </div>
                )}
                {active ? (
                  active.git?.binary ? <p className="small faint pr-tab-body">{active.file} is a binary file, so there are no lines to show.</p>
                    : !active.patch ? <p className="small faint pr-tab-body">{active.state === 'renamed' ? `Renamed from ${active.git?.oldPath} with no line changes.` : 'No line changes in this file.'}</p>
                      : <DiffView key={active.file} change={active} changes={files} onSelectChange={(c) => setActiveFile(c.file)} source={diffSource} sessionId={session} width={0} onClose={() => setActiveFile(null)}
                        readOnlyReason={`This is the ${w.noun} diff from ${w.site}, so line comments are off here. To answer a reviewer, reply in the thread under Conversation. To ask the agent for a change, select threads and choose Send to agent.`}
                        unchangedNote={`Only the changed lines are shown: the ${w.noun} diff from ${w.site} does not include the rest of the file.`} />
                ) : <p className="small faint pr-tab-body">Choose a file to see its changes.</p>}
              </div>
            </>
          )}
        </div>
      )}

      {tab === 'checks' && (
        <div className="pr-tab-body" role="tabpanel" id={`${paneId}-panel-checks`} aria-labelledby={`${paneId}-tab-checks`}>
          <div className="pr-tab-section-head">
            <h3 className="ov-label grow">{checks.label}</h3>
            {onSendToAgent && failing.length > 0 && (
              <button type="button" className="btn sm primary" disabled={working} title={caps.failing_logs.available ? 'Sends the failing checks with their trimmed logs' : 'Sends the failing check names and links'} onClick={() => void sendFailingChecks()}>
                {busy === 'send' ? 'Sending...' : 'Send failing checks to agent'}
              </button>
            )}
          </div>
          {open && (
          <div className="pr-tab-watch" role="group" aria-label="Watch checks">
            <label className="check-item small"><input className="control-check" type="checkbox" checked={watch.watch} onChange={(e) => setWatch({ ...watch, watch: e.target.checked })} /> Re-check every 45 seconds while this tab is open</label>
            {onSendToAgent && (
              <label className="check-item small" title="Failures already showing when you turn this on are not sent">
                <input className="control-check" type="checkbox" checked={watch.autoFix} disabled={!watch.watch} onChange={(e) => toggleAutoFix(e.target.checked)} /> Send new check failures to the agent
              </label>
            )}
          </div>
          )}
          {!caps.failing_logs.available && failing.length > 0 && <p className="small faint" role="note">{caps.failing_logs.reason}</p>}
          {view.checks.length === 0 && <EmptyState size="inline" title={`No checks have reported on this ${w.noun}.`} />}
          <ul className="pr-list">
            {view.checks.map((c, i) => {
              const b = checkStateBadge(c.state);
              const log = c.run_id ? logs[c.run_id] : undefined;
              return (
                <li key={`${c.name}-${c.run_id ?? i}`} className="pr-check-block">
                  <div className="pr-check-row">
                    <span className={`badge-pill ${b.tone}`}>{b.label}</span>
                    <span className="pr-check-name grow">{c.name}</span>
                    <span className="pr-check-dur">{formatDuration(c.duration_secs)}</span>
                    {c.state === 'failed' && caps.failing_logs.available && c.run_id && (
                      <button type="button" className="btn sm ghost" disabled={log?.loading} onClick={() => log?.text !== undefined ? setLogs((all) => { const next = { ...all }; delete next[c.run_id!]; return next; }) : void fetchLog(c)}>
                        {log?.loading ? 'Reading log...' : log?.text !== undefined ? 'Hide log' : 'Show log'}
                      </button>
                    )}
                    {c.details_url && <a className="btn sm ghost" href={c.details_url} target="_blank" rel="noopener noreferrer">Details</a>}
                  </div>
                  {log?.error && <p className="error small" role="alert">{log.error}</p>}
                  {log?.text !== undefined && (log.text ? <pre className="pr-check-log" aria-label={`Log of ${c.name}`}>{log.text}</pre> : <p className="small faint">The log is empty.</p>)}
                </li>
              );
            })}
          </ul>
        </div>
      )}
    </>,
  );
}

/** The create form for the chat's branch (`pr:new`); on success the tab becomes that pull request. */
function PrCreate({ source, chat, paneId, position, layoutControl, onClose, onToast, onCreated }: PaneProps & { onCreated: (n: number) => void }) {
  const [status, setStatus] = useState<(PrGlanceData & { branch: string }) | null>(null);
  const [branches, setBranches] = useState<string[]>([]);
  const [loadError, setLoadError] = useState('');
  const [loading, setLoading] = useState(true);
  const [title, setTitle] = useState('');
  const [body, setBody] = useState('');
  const [base, setBase] = useState('main');
  const [asDraft, setAsDraft] = useState(false);
  const [commitMsg, setCommitMsg] = useState('');
  const [written, setWritten] = useState<Authorship | null>(null);
  const [drafting, setDrafting] = useState(false);
  const [creating, setCreating] = useState(false);
  const [error, setError] = useState('');
  const alive = useRef(true);
  useEffect(() => { alive.current = true; return () => { alive.current = false; }; }, []);
  const fl = forgeLabels(status?.forge);
  const noun = fl.requestLabel.toLowerCase();

  const load = useCallback(async () => {
    setLoading(true);
    setLoadError('');
    try {
      const [pr, list] = await Promise.all([
        source.command({ type: 'git_pr_status', session_id: chat.id }, 'git_pr_status', 30000),
        source.command({ type: 'git_branches', session_id: chat.id }, 'git_branches', 30000).catch(() => null),
      ]);
      if (!alive.current) return;
      const st = pr.pr as (PrGlanceData & { branch: string }) | undefined;
      if (!st) { setLoadError('The forge returned no details.'); return; }
      // The branch already has an open pull request: show it instead of a second form.
      if (st.existing_pr?.state === 'OPEN') { onCreated(st.existing_pr.number); return; }
      setStatus(st);
      const names = Array.isArray(list?.branches) ? (list!.branches as string[]).filter((b) => b !== st.branch) : [];
      setBranches(names);
      setBase((current) => names.includes(current) ? current : names.includes('main') ? 'main' : names.includes('master') ? 'master' : names[0] ?? current);
    } catch (cause) {
      if (alive.current) setLoadError(reason(cause, 'Noyce did not answer. Check that it is running, then select Retry.'));
    } finally {
      if (alive.current) setLoading(false);
    }
  }, [source, chat.id, onCreated]); // eslint-disable-line react-hooks/exhaustive-deps

  useEffect(() => { void load(); }, [chat.id]); // eslint-disable-line react-hooks/exhaustive-deps

  const draftFromDiff = async () => {
    if (!chat.workspace) return;
    setDrafting(true);
    setError('');
    try {
      // The chat's agent writes the text when it can (up to about a minute); otherwise a labelled template.
      const res = await source.command({ type: 'pr_loop_draft', workspace: chat.workspace, base, session_id: chat.id }, 'pr_loop_draft', 70000);
      const d = res.draft as DraftProposal | undefined;
      if (res.ok && d) {
        setCommitMsg(d.commit_message);
        setTitle(d.pr_title);
        setBody(d.pr_body);
        setWritten(res.written && typeof res.written === 'object' ? (res.written as Authorship) : null);
      } else {
        setError((res.error as { message?: string } | undefined)?.message ?? 'Could not draft the text from the changes. Check that the folder is a git repository, then try again.');
      }
    } catch (cause) {
      setError(`Could not draft the text from the changes. ${reason(cause, 'Noyce did not answer. Try again.')}`);
    } finally {
      setDrafting(false);
    }
  };

  const create = async () => {
    if (!status) return;
    setCreating(true);
    setError('');
    try {
      const reply = await source.command({ type: 'git_open_pr', session_id: chat.id, title: title.trim(), body, base: base.trim(), draft: asDraft }, 'git_action_ack', 120000);
      onToast(typeof reply.message === 'string' ? reply.message : `${asDraft ? 'Draft ' : ''}${noun} opened.`);
      const after = await source.command({ type: 'git_pr_status', session_id: chat.id }, 'git_pr_status', 30000).catch(() => null);
      const created = (after?.pr as PrGlanceData | undefined)?.existing_pr;
      if (created) onCreated(created.number);
      else setError(`The ${noun} was created, but ${fl.shortLabel === 'MR' ? 'GitLab' : 'the forge'} has not listed it yet. Select Refresh in a moment to open it here.`);
    } catch (cause) {
      setError(reason(cause, `Noyce did not answer, so the ${noun} may not exist. Check the forge before you try again.`));
    } finally {
      if (alive.current) setCreating(false);
    }
  };

  const blocked = !status ? '' : !status.remote ? `This branch has no origin remote, so there is nowhere to open a ${noun}. Add one with git remote add origin <url>, then select Refresh.`
    : !status.branch ? `Check out a branch first: a ${noun} needs a branch to come from.` : '';
  const sameBranch = Boolean(status && base.trim() === status.branch);
  const last = status?.existing_pr;
  return (
    <section className="panel pr-tab" data-pane={paneId} style={position} aria-label={`New ${noun}`}>
      <header className="diff-head pr-tab-head">
        {layoutControl}
        <span className="grow ellipsis pr-tab-title"><b>New {noun}</b>{status?.branch && <span> from {status.branch}</span>}</span>
        <button type="button" className="icon-btn" aria-label="Refresh" title="Read the branch again" disabled={loading} onClick={() => void load()}><Icon name="refresh" size={16} /></button>
        <button type="button" className="icon-btn" aria-label="Close tab" title="Close tab" onClick={onClose}><Icon name="close" size={16} /></button>
      </header>
      <div className="pr-tab-body">
        {loadError ? (
          <LoadError
            what="this branch"
            title={/not inside a git repository|not a git repository/i.test(loadError) ? 'Not a Git repository' : 'Could not read this branch'}
            reason={loadError}
            tone={/not inside a git repository|not a git repository/i.test(loadError) ? 'neutral' : 'danger'}
            icon={/not inside a git repository|not a git repository/i.test(loadError) ? <Icon name="branch" size={20} /> : undefined}
            retryLabel={loading ? 'Checking...' : 'Check again'}
            onRetry={() => void load()}
          />
        ) : !status ? <div className="sk-wrap" aria-label="Loading the branch"><SkRows n={4} icon={false} /></div> : (
          <form className="pr-create" onSubmit={(e) => { e.preventDefault(); if (!blocked && !sameBranch && title.trim()) void create(); }}>
            {status.gh_error && <p className="error small" role="alert">{status.gh_error}</p>}
            {blocked && <p className="notice warn small" role="status">{blocked}</p>}
            {last && <p className="small faint" role="note">The last {noun} from this branch, {fl.numberPrefix}{last.number}, is {last.state.toLowerCase()}. This opens a new one.</p>}
            <div className="row-actions">
              <button type="button" className="btn sm outline" disabled={drafting || !chat.workspace} title={chat.workspace ? 'Ask the agent to write the title and description from the changes' : undefined} onClick={() => void draftFromDiff()}>
                {drafting ? 'Asking the agent...' : 'Draft from changes'}
              </button>
              {!chat.workspace && <span className="small faint">This chat has no project folder, so there are no changes to draft from.</span>}
            </div>
            {written && (() => {
              const said = authorshipText(written, false, 'use it');
              return <p className="small faint git-written" role="status"><span className={`git-written-tag${written.source === 'template' ? ' template' : ''}`}>{said.tag}</span> {said.text}</p>;
            })()}
            <label className="pr-field">
              <span>Target branch</span>
              {branches.length ? (
                <Select aria-label="Target branch" value={base} onValueChange={setBase}>{branches.map((b) => <SelectOption key={b} value={b}>{b}</SelectOption>)}</Select>
              ) : <input type="text" value={base} onChange={(e) => setBase(e.target.value)} />}
              <span className="small faint">Pick another feature branch to stack this {noun} on it.</span>
            </label>
            <label className="pr-field"><span>Title</span>
              <input type="text" value={title} placeholder="Short summary" onChange={(e) => setTitle(e.target.value)} />
            </label>
            <label className="pr-field"><span>Description</span>
              <textarea rows={6} value={body} placeholder="What changed and how you checked it" onChange={(e) => setBody(e.target.value)} />
            </label>
            {commitMsg && (
              <label className="pr-field"><span>Suggested commit message (copy it into your commit; this form does not commit)</span>
                <input type="text" value={commitMsg} onChange={(e) => setCommitMsg(e.target.value)} />
              </label>
            )}
            <label className="check-item small">
              <input className="control-check" type="checkbox" checked={asDraft} onChange={(e) => setAsDraft(e.target.checked)} />
              <span>Create as draft{status.forge === 'gitlab' ? ' (adds "Draft:" to the title)' : ''}. Reviewers are not asked until you mark it ready.</span>
            </label>
            {sameBranch && <p className="error small" role="status">Choose a target branch different from {status.branch}.</p>}
            {error && <p className="error small" role="alert">{error}</p>}
            <div className="row-actions">
              <button type="submit" className="btn primary sm" disabled={creating || Boolean(blocked) || sameBranch || !title.trim() || !base.trim()}>
                {creating ? 'Pushing and creating...' : `Create ${asDraft ? 'draft ' : ''}${noun}`}
              </button>
              <span className="small faint">Pushes {status.branch || 'the branch'} to origin first.</span>
            </div>
          </form>
        )}
      </div>
    </section>
  );
}
