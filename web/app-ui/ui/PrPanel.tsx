import { useCallback, useEffect, useRef, useState } from 'react';
import type { Chat, Source } from '../data/source';
import { Icon } from './Icon';
import { Select, SelectOption } from './Select';
import {
  checkStateBadge,
  formatDuration,
  formatFixChecksPrompt,
  formatFixCommentPrompt,
  type CiWatchEvent,
  type DraftProposal,
  type PrDetails,
  type PrReviewComment,
  type PrWatchConfig,
  type StackEntry,
} from './pr-loop-helpers';

type Props = {
  source: Source;
  chat: Chat;
  onSendToAgent: (prompt: string) => void;
  onToast: (message: string) => void;
};

const NO_WORKSPACE = 'Could not read the pull request: this chat has no project folder. Why: Gnomcode could not find where the chat runs. Recovery: reopen the chat from its project, or start a new chat in the project folder.';

export function PrLoopSection({ source, chat, onSendToAgent, onToast }: Props) {
  const [open, setOpen] = useState(false);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [branch, setBranch] = useState<string>('');
  const [pr, setPr] = useState<PrDetails | null>(null);
  const [stack, setStack] = useState<StackEntry[]>([]);
  const [worktreeBranches, setWorktreeBranches] = useState<string[]>([]);
  const [watch, setWatch] = useState<PrWatchConfig>({ watch_enabled: false, auto_fix: false });
  const [watchEvent, setWatchEvent] = useState<CiWatchEvent>({ action: 'none' });
  const [fixing, setFixing] = useState(false);
  // Chat passes fresh callbacks on every render; keep them in refs so loadStatus stays stable
  // and the panel does not refetch (and re-send auto-fix prompts) on every parent render.
  const sendRef = useRef(onSendToAgent);
  const toastRef = useRef(onToast);
  sendRef.current = onSendToAgent;
  toastRef.current = onToast;
  const inFlight = useRef(false);

  // Draft commit + PR state (editable before use)
  const [draftOpen, setDraftOpen] = useState(false);
  const [draftCommit, setDraftCommit] = useState('');
  const [draftTitle, setDraftTitle] = useState('');
  const [draftBody, setDraftBody] = useState('');
  const [baseBranch, setBaseBranch] = useState('main');
  const [creatingPr, setCreatingPr] = useState(false);

  const loadStatus = useCallback(async () => {
    if (!chat.workspace || !source.command) { setError(NO_WORKSPACE); return; }
    if (inFlight.current) return;
    inFlight.current = true;
    setLoading(true);
    setError(null);
    try {
      const res = await source.command(
        { type: 'pr_loop_status', workspace: chat.workspace, session_id: chat.id },
        'pr_loop_status',
        15000,
      );
      setBranch(String(res.branch ?? ''));
      setPr((res.pr as PrDetails | null) ?? null);
      setStack(Array.isArray(res.stack) ? (res.stack as StackEntry[]) : []);
      setWorktreeBranches(
        Array.isArray(res.worktree_branches) ? (res.worktree_branches as string[]) : [],
      );
      if (res.watch && typeof res.watch === 'object') {
        setWatch(res.watch as PrWatchConfig);
      }
      if (res.watch_event && typeof res.watch_event === 'object') {
        const ev = res.watch_event as CiWatchEvent;
        setWatchEvent(ev);
        if (ev.action === 'auto_fix' && ev.prompt) {
          sendRef.current(ev.prompt);
          toastRef.current('Auto-fix enabled: sent failing CI check names to agent.');
        }
      }
      if (res.ok === false && res.error && typeof res.error === 'object') {
        const errObj = res.error as { message?: string };
        setError(errObj.message ?? 'Could not load PR status. Recovery: refresh or check gh auth status.');
      }
    } catch (e) {
      setError(
        `Could not load PR status: ${e instanceof Error ? e.message : String(e)}. Why: daemon command failed. Recovery: check connection and click Refresh.`,
      );
    } finally {
      inFlight.current = false;
      setLoading(false);
    }
  }, [chat.id, chat.workspace, source]);

  useEffect(() => {
    if (open) void loadStatus();
  }, [open, loadStatus]);

  // While the panel is open and watching is on, re-check CI every 45s (paused when the tab is hidden).
  useEffect(() => {
    if (!open || !watch.watch_enabled) return;
    const id = window.setInterval(() => {
      if (document.visibilityState === 'visible') void loadStatus();
    }, 45000);
    return () => window.clearInterval(id);
  }, [open, watch.watch_enabled, loadStatus]);

  async function handleFixAllChecks() {
    if (!pr || !source.command || !chat.workspace) return;
    const failing = pr.checks.filter((c) => c.state === 'failed');
    if (failing.length === 0) return;
    setFixing(true);
    try {
      const logs: Record<string, string> = {};
      const missing: string[] = [];
      for (const check of failing) {
        try {
          const logRes = await source.command(
            { type: 'pr_loop_check_log', workspace: chat.workspace, check },
            'pr_loop_check_log',
            15000,
          );
          if (logRes.ok && typeof logRes.log === 'string') {
            logs[check.name] = logRes.log;
          } else {
            missing.push(check.name);
          }
        } catch {
          missing.push(check.name);
        }
      }
      const prompt = formatFixChecksPrompt(pr.head_branch || branch, pr.number, failing, logs);
      onSendToAgent(prompt);
      onToast(
        missing.length > 0
          ? `Sent ${failing.length} failing check(s) to agent, but logs were missing for ${missing.join(', ')}. Why: the run may still be in progress or gh is not signed in. Recovery: run 'gh auth status', refresh, and send again.`
          : `Sent ${failing.length} failing check(s) to agent.`,
      );
    } finally {
      setFixing(false);
    }
  }

  function handleFixComment(comment: PrReviewComment) {
    const prompt = formatFixCommentPrompt(pr?.head_branch || branch, pr?.number ?? null, comment);
    onSendToAgent(prompt);
    onToast(`Sent review comment from @${comment.author} to agent.`);
  }

  async function handleDraftFromDiff() {
    if (!chat.workspace || !source.command) { setError(NO_WORKSPACE); return; }
    setError(null);
    try {
      const res = await source.command(
        { type: 'pr_loop_draft', workspace: chat.workspace, base: baseBranch },
        'pr_loop_draft',
        10000,
      );
      if (res.ok && res.draft && typeof res.draft === 'object') {
        const d = res.draft as DraftProposal;
        setDraftCommit(d.commit_message);
        setDraftTitle(d.pr_title);
        setDraftBody(d.pr_body);
        setDraftOpen(true);
      } else {
        const msg = (res.error as { message?: string } | undefined)?.message;
        setError(msg ?? 'Could not draft commit and PR text. Recovery: verify git status in this workspace.');
      }
    } catch (e) {
      setError(`Could not draft from diff: ${e instanceof Error ? e.message : String(e)}. Recovery: retry.`);
    }
  }

  async function handleCreateStackedPr() {
    if (!chat.workspace || !source.command) { setError(NO_WORKSPACE); return; }
    if (!draftTitle.trim()) {
      setError('Could not create PR: title is empty. Why: a PR requires a title. Recovery: click Draft from diff or enter a title.');
      return;
    }
    setCreatingPr(true);
    setError(null);
    try {
      const res = await source.command(
        {
          type: 'pr_loop_create_stacked',
          workspace: chat.workspace,
          title: draftTitle.trim(),
          body: draftBody,
          base_branch: baseBranch,
        },
        'pr_loop_create_stacked',
        20000,
      );
      if (res.ok) {
        onToast(`Created PR targeting ${baseBranch}.`);
        setDraftOpen(false);
        await loadStatus();
      } else {
        const msg = (res.error as { message?: string } | undefined)?.message;
        setError(msg ?? 'Could not create stacked PR. Recovery: push both branches and retry.');
      }
    } catch (e) {
      setError(`Could not create PR: ${e instanceof Error ? e.message : String(e)}. Recovery: push the branch and retry.`);
    } finally {
      setCreatingPr(false);
    }
  }

  async function handleWatchToggle(nextWatch: boolean, nextAutoFix: boolean) {
    if (!source.command) return;
    const prev = watch;
    setWatch({ ...watch, watch_enabled: nextWatch, auto_fix: nextWatch ? nextAutoFix : false });
    try {
      const res = await source.command(
        {
          type: 'pr_loop_watch_config',
          session_id: chat.id,
          watch_enabled: nextWatch,
          auto_fix: nextWatch ? nextAutoFix : false,
        },
        'pr_loop_watch_config',
        8000,
      );
      if (!res.ok) {
        setWatch(prev);
        const msg = (res.error as { message?: string } | undefined)?.message;
        setError(msg ?? 'Could not update PR watch setting. Recovery: retry.');
      }
    } catch {
      setWatch(prev);
    }
  }

  const failingChecks = pr ? pr.checks.filter((c) => c.state === 'failed') : [];
  const baseOptions = Array.from(new Set(['main', ...worktreeBranches.filter((b) => b && b !== branch)])).map(
    (b) => ({ value: b, label: b }),
  );

  return (
    <section className="pr-loop-section" aria-label="Pull request loop">
      <button
        type="button"
        className="ov-row"
        aria-expanded={open}
        onClick={() => setOpen((v) => !v)}
      >
        <Icon name="branch" />
        <span className="grow">Pull request</span>
        {pr && <span className="badge-pill">#{pr.number}</span>}
        {failingChecks.length > 0 && <span className="badge-pill danger">{failingChecks.length} FAIL</span>}
      </button>

      {open && (
        <div className="pr-loop-body">
          <div className="pr-loop-toolbar">
            <button type="button" className="btn sm outline" onClick={() => void loadStatus()} disabled={loading}>
              {loading ? 'Refreshing...' : 'Refresh'}
            </button>
            <button type="button" className="btn sm outline" onClick={() => void handleDraftFromDiff()}>
              Draft from diff
            </button>
          </div>

          {error && (
            <div className="notice warn" role="alert">
              {error}
            </div>
          )}

          {watchEvent.action === 'offer_fix' && (
            <div className="notice warn" role="status">
              <div className="pr-watch-alert">
                <span>{watchEvent.message}</span>
                <button
                  type="button"
                  className="btn sm primary"
                  onClick={() => void handleFixAllChecks()}
                  disabled={fixing}
                >
                  Fix failing checks
                </button>
              </div>
            </div>
          )}

          {pr && (
            <div className="set-card pr-card">
              <div className="pr-head">
                <a href={pr.url} target="_blank" rel="noreferrer" className="pr-title-link">
                  #{pr.number} {pr.title}
                </a>
                <div className="pr-meta-row">
                  <span className="badge-pill">{pr.state}</span>
                  <span className={`badge-pill ${pr.mergeable === 'MERGEABLE' ? 'ok' : pr.mergeable === 'CONFLICTING' ? 'danger' : ''}`}>
                    {pr.mergeable}
                  </span>
                  <span className="pr-branch-pair">{pr.head_branch} -&gt; {pr.base_branch}</span>
                </div>
              </div>

              <div className="pr-subhead">
                <span>CI checks ({pr.checks.length})</span>
                {failingChecks.length > 0 && (
                  <button
                    type="button"
                    className="btn sm primary"
                    onClick={() => void handleFixAllChecks()}
                    disabled={fixing}
                  >
                    {fixing ? 'Sending...' : 'Send failing checks to agent'}
                  </button>
                )}
              </div>

              {pr.checks.length === 0 ? (
                <p className="pr-empty">No CI checks reported yet.</p>
              ) : (
                <ul className="pr-list">
                  {pr.checks.map((c, ci) => {
                    const b = checkStateBadge(c.state);
                    return (
                      <li key={`${c.name}-${c.run_id ?? ci}`} className="pr-check-row">
                        <span className={`badge-pill ${b.tone}`} aria-label={`Check ${c.state}`}>{b.label}</span>
                        <span className="pr-check-name">{c.name}</span>
                        <span className="pr-check-dur">{formatDuration(c.duration_secs)}</span>
                      </li>
                    );
                  })}
                </ul>
              )}

              <div className="pr-subhead">
                <span>Reviews ({pr.reviews.length})</span>
              </div>
              {pr.reviews.length === 0 ? (
                <p className="pr-empty">No review comments.</p>
              ) : (
                <ul className="pr-list">
                  {pr.reviews.map((rev) => (
                    <li key={rev.id} className="pr-review-row">
                      <div className="pr-review-top">
                        <strong>@{rev.author}</strong>
                        <span className="badge-pill">{rev.state}</span>
                        <button
                          type="button"
                          className="btn sm outline"
                          onClick={() => handleFixComment(rev)}
                        >
                          Send to agent
                        </button>
                      </div>
                      {rev.path && (
                        <div className="pr-review-loc">
                          {rev.path}{rev.line ? `:${rev.line}` : ''}
                        </div>
                      )}
                      <p className="pr-review-body">{rev.body}</p>
                    </li>
                  ))}
                </ul>
              )}
            </div>
          )}

          {stack.length > 0 && (
            <div className="set-card pr-card">
              <div className="pr-subhead">
                <span>Stacked PRs ({stack.length})</span>
              </div>
              <ol className="pr-stack-list">
                {stack.map((entry, idx) => (
                  <li key={entry.branch} className={`pr-stack-item ${entry.is_current ? 'current' : ''}`}>
                    <div className="pr-stack-row">
                      <span className="badge-pill">{idx + 1}</span>
                      <span className="pr-stack-branch">{entry.branch}</span>
                      <span className="pr-stack-base">on {entry.base_branch}</span>
                      {entry.pr_state && <span className="badge-pill">{entry.pr_state}</span>}
                    </div>
                    {entry.rebase_hint && (
                      <div className="notice warn pr-rebase-hint">{entry.rebase_hint}</div>
                    )}
                  </li>
                ))}
              </ol>
            </div>
          )}

          {draftOpen && (
            <div className="set-card pr-card">
              <div className="pr-subhead">
                <span>Draft commit and PR</span>
                <button type="button" className="btn sm ghost" onClick={() => setDraftOpen(false)}>
                  Close
                </button>
              </div>
              <label className="pr-field">
                <span>Suggested commit message (copy it into your commit)</span>
                <input
                  type="text"
                  value={draftCommit}
                  onChange={(e) => setDraftCommit(e.target.value)}
                  placeholder="feat(scope): summary"
                />
              </label>
              <label className="pr-field">
                <span>PR title</span>
                <input
                  type="text"
                  value={draftTitle}
                  onChange={(e) => setDraftTitle(e.target.value)}
                  placeholder="PR title"
                />
              </label>
              <label className="pr-field">
                <span>Base branch (stack onto another worktree)</span>
                <Select aria-label="Base branch" value={baseBranch} onValueChange={setBaseBranch}>{baseOptions.map((o) => <SelectOption key={o.value} value={o.value}>{o.label}</SelectOption>)}</Select>
              </label>
              <label className="pr-field">
                <span>PR description</span>
                <textarea
                  rows={4}
                  value={draftBody}
                  onChange={(e) => setDraftBody(e.target.value)}
                />
              </label>
              <div className="pr-loop-toolbar">
                <button
                  type="button"
                  className="btn sm primary"
                  onClick={() => void handleCreateStackedPr()}
                  disabled={creatingPr}
                >
                  {creatingPr ? 'Creating...' : 'Create PR'}
                </button>
              </div>
            </div>
          )}

          <div className="set-card pr-card pr-watch-card">
            <label className="pr-toggle-row">
              <input
                type="checkbox"
                className="control-check"
                checked={watch.watch_enabled}
                onChange={(e) => void handleWatchToggle(e.target.checked, watch.auto_fix)}
              />
              <span>Re-check CI every 45s while this panel is open</span>
            </label>
            <label className="pr-toggle-row">
              <input
                type="checkbox"
                className="control-check"
                checked={watch.auto_fix}
                disabled={!watch.watch_enabled}
                onChange={(e) => void handleWatchToggle(watch.watch_enabled, e.target.checked)}
              />
              <span>Send failing check names to this session when CI fails (opt-in)</span>
            </label>
          </div>
        </div>
      )}
    </section>
  );
}
