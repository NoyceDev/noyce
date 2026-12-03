import { useCallback, useEffect, useMemo, useRef, useState, type CSSProperties } from 'react';
import type { Change, Chat, GitBranch, GitBranchDetail, GitLogEntry, GitStashEntry, Source } from '../data/source';
import { Confirm } from './Confirm';
import { ago } from './format';
import { Icon } from './Icon';
import { forgeLabels, type ForgeKind } from '../shell/forge';
import { PaneDragHandle } from './WorkspaceLayout';

interface PrCheck { name: string; status: string; conclusion: string; details_url: string }
interface PrReview { author: string; state: string; body: string }
interface PrApprovals { approved: boolean; approved_count: number; approvals_required: number; approved_by: string[]; approved_by_me?: boolean; blocked_reason?: string | null }
interface PrStatusData {
  forge?: ForgeKind;
  approvals?: PrApprovals | null;
  branch: string;
  remote: string | null;
  dirty: boolean;
  existing_pr: { number: number; url: string; state: string; title: string; base_branch: string; is_draft?: boolean } | null;
  checks: PrCheck[];
  reviews: PrReview[];
  gh_error: string | null;
}

function approvalSummary(a: PrApprovals): string {
  if (a.approvals_required > 0) return `${a.approved_count} of ${a.approvals_required} required`;
  return a.approved_count > 0 ? String(a.approved_count) : 'none required';
}

function approvalState(a: PrApprovals): string {
  const met = a.approved_count > 0 && a.approved_count >= a.approvals_required;
  return met ? 'Approved' : a.approvals_required > 0 ? 'Waiting for approvals' : 'No approvals yet';
}

const dirtyChoices = [
  { id: 'commit', label: 'Commit first', detail: 'Commit all changed and new files to the current branch, then switch.' },
  { id: 'stash', label: 'Stash and switch', detail: 'Save staged, unstaged, and new files to a Git stash, then switch. Restore the stash from Stashes when ready.' },
  { id: 'move', label: 'Move to a new worktree', detail: 'Move the changes to a new branch and folder based on the current branch. Git keeps a stash backup.' },
] as const;

export function GitPane({
  source,
  chat,
  changes,
  gitBranch,
  worktreeBranch,
  hasOrigin = false,
  hasUnsavedFiles = false,
  focusSearchSeq = 0,
  position,
  onOpenDiff,
  onRefresh,
  onSendFeedback,
  onStashesCount,
  onToast,
  onClose,
}: {
  source: Source;
  chat: Chat;
  changes: Change[];
  gitBranch: GitBranch | null;
  worktreeBranch: string | null;
  hasOrigin?: boolean;
  hasUnsavedFiles?: boolean;
  focusSearchSeq?: number;
  position?: CSSProperties;
  onOpenDiff: (c: Change) => void;
  onRefresh: () => void;
  onSendFeedback?: (text: string) => Promise<boolean>;
  onStashesCount?: (count: number) => void;
  onToast: (m: string) => void;
  onClose: () => void;
}) {
  const branchSearchRef = useRef<HTMLInputElement>(null);
  const [branches, setBranches] = useState<string[] | null>(null);
  const [branchDetails, setBranchDetails] = useState<GitBranchDetail[]>([]);
  const [checkoutDirty, setCheckoutDirty] = useState<boolean | null>(null);
  const [branchQuery, setBranchQuery] = useState('');
  const [switchTarget, setSwitchTarget] = useState('');
  const [switchChoice, setSwitchChoice] = useState<(typeof dirtyChoices)[number] | null>(null);
  const [switchCommitMsg, setSwitchCommitMsg] = useState('');
  const [stashes, setStashes] = useState<GitStashEntry[]>([]);
  const [commits, setCommits] = useState<GitLogEntry[]>([]);
  const [commitMsg, setCommitMsg] = useState('');
  const [dropTarget, setDropTarget] = useState<GitStashEntry | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [branchesFailed, setBranchesFailed] = useState(false);
  const [stashError, setStashError] = useState('');
  const [logError, setLogError] = useState('');
  const [pushPending, setPushPending] = useState(false);
  const [pr, setPr] = useState<PrStatusData | null>(null);
  const [prLoading, setPrLoading] = useState(false);
  const [prTitle, setPrTitle] = useState('');
  const [prBody, setPrBody] = useState('');
  const [prBase, setPrBase] = useState('main');
  const [selectedChecks, setSelectedChecks] = useState<Record<number, boolean>>({});
  const [selectedReviews, setSelectedReviews] = useState<Record<number, boolean>>({});
  const [confirmMerge, setConfirmMerge] = useState(false);
  const lastReason = useRef('');

  const branch = worktreeBranch || gitBranch?.name || '';
  const isDetached = branch === 'HEAD (detached)' || branch === '';
  const hasChanges = checkoutDirty ?? changes.length > 0;
  const hasStaged = changes.some((c) => c.git?.staged);
  const canMove = !worktreeBranch;

  const draftFiles = useMemo(() => {
    if (!hasUnsavedFiles) return [] as string[];
    const prefix = `gnomcode-file-draft:${chat.workspace || chat.id}:`;
    try { return Object.keys(localStorage).filter((key) => key.startsWith(prefix)).map((key) => key.slice(prefix.length)); } catch { return []; }
  }, [chat.workspace, chat.id, hasUnsavedFiles]);
  const draftNames = draftFiles.length > 5 ? `${draftFiles.slice(0, 5).join(', ')} and ${draftFiles.length - 5} more` : draftFiles.join(', ');

  const loadAll = useCallback(async () => {
    setError('');
    setBranchesFailed(false);
    const [bRes, sRes, lRes] = await Promise.allSettled([
      source.command({ type: 'git_branches', session_id: chat.id }, 'git_branches'),
      source.command({ type: 'git_stashes', session_id: chat.id }, 'git_stashes'),
      source.command({ type: 'git_log', session_id: chat.id, limit: 20 }, 'git_log'),
    ]);
    if (bRes.status === 'fulfilled') {
      const list = Array.isArray(bRes.value.branches) ? bRes.value.branches.filter((x): x is string => typeof x === 'string') : [];
      setBranches(list);
      setCheckoutDirty(typeof bRes.value.dirty === 'boolean' ? bRes.value.dirty : null);
      setBranchDetails(Array.isArray(bRes.value.details) ? (bRes.value.details as GitBranchDetail[]) : []);
    } else {
      setBranches([]);
      setError(`Could not load branches. ${bRes.reason instanceof Error ? bRes.reason.message : 'Gnomcode did not answer.'} Your files are unchanged. Check that this workspace is a Git repository and the desktop is online, then press Retry.`);
      setBranchesFailed(true);
    }
    if (sRes.status === 'fulfilled' && Array.isArray(sRes.value.stashes)) {
      const list = sRes.value.stashes as GitStashEntry[];
      setStashes(list);
      setStashError('');
      onStashesCount?.(list.length);
    } else {
      setStashError(`Could not load stashes. ${sRes.status === 'rejected' && sRes.reason instanceof Error ? sRes.reason.message : 'The desktop returned no stash list.'} Use Refresh to retry; existing stashes are not affected.`);
    }
    if (lRes.status === 'fulfilled' && Array.isArray(lRes.value.commits)) {
      setCommits(lRes.value.commits as GitLogEntry[]);
      setLogError('');
    } else {
      setLogError(`Could not load recent commits. ${lRes.status === 'rejected' && lRes.reason instanceof Error ? lRes.reason.message : 'The desktop returned no commit list.'} Use Refresh to retry.`);
    }
  }, [source, chat.id, onStashesCount]);

  useEffect(() => {
    void loadAll();
  }, [loadAll]);

  useEffect(() => {
    // Focusing the search on a phone would raise the on-screen keyboard over the sections.
    if (typeof window.matchMedia === 'function' && window.matchMedia('(max-width: 760px)').matches) return;
    branchSearchRef.current?.focus();
  }, [focusSearchSeq, chat.id]);

  useEffect(() => {
    setPr(null);
    setPushPending(false);
  }, [chat.id]);

  const detailByName = useMemo(() => new Map(branchDetails.map((d) => [d.name, d])), [branchDetails]);
  const queryTrimmed = branchQuery.trim();
  const filteredBranches = useMemo(
    () => (branches ?? []).filter((b) => b.toLowerCase().includes(queryTrimmed.toLowerCase())),
    [branches, queryTrimmed],
  );
  const canCreateBranch = Boolean(branches && queryTrimmed && !branches.includes(queryTrimmed));

  const runAction = async (req: Record<string, unknown>, fallback: string): Promise<boolean> => {
    setBusy(true);
    setError('');
    try {
      const reply = await source.command({ ...req, session_id: chat.id }, 'git_action_ack', 60000);
      onToast(typeof reply.message === 'string' ? reply.message : fallback);
      onRefresh();
      await loadAll();
      return true;
    } catch (cause) {
      const reason = cause instanceof Error ? cause.message : 'The desktop returned no error details.';
      lastReason.current = reason;
      // Refresh first: loading clears the error line, and the reason must stay visible.
      await loadAll();
      setError(reason);
      return false;
    } finally {
      setBusy(false);
    }
  };

  const selectBranch = (name: string, create: boolean) => {
    if (draftNames || busy) return;
    if (!create && hasChanges) {
      setError('');
      setSwitchTarget(name);
      setSwitchChoice(null);
      return;
    }
    void runAction({ type: 'git_switch_branch', branch: name, create }, `Switched to ${name}.`).then((ok) => {
      if (ok) { setBranchQuery(''); setSwitchTarget(''); setSwitchChoice(null); }
    });
  };

  const handleCommit = async (push: boolean) => {
    const trimmed = commitMsg.trim();
    if (!trimmed || busy) return;
    const ok = await runAction(
      { type: 'git_commit', message: trimmed, staged_only: hasStaged, push },
      push ? 'Committed and pushed.' : 'Committed.',
    );
    if (ok) { setCommitMsg(''); return; }
    // The commit itself landed; only the push failed. Keep the work, clear the box, offer Push.
    if (push && /push failed/i.test(lastReason.current)) {
      setCommitMsg('');
      setPushPending(true);
    }
  };

  const handlePush = async () => {
    const ok = await runAction({ type: 'git_push' }, 'Pushed to origin.');
    if (ok) setPushPending(false);
  };

  const loadPr = async () => {
    setPrLoading(true);
    setPr(null);
    setConfirmMerge(false);
    setError('');
    setPrTitle('');
    setPrBody('');
    setPrBase('main');
    setSelectedChecks({});
    setSelectedReviews({});
    try {
      const reply = await source.command({ type: 'git_pr_status', session_id: chat.id }, 'git_pr_status', 30000);
      const status = reply.pr as PrStatusData | undefined;
      if (status) {
        setPr(status);
        if (status.existing_pr?.base_branch) setPrBase(status.existing_pr.base_branch);
      } else {
        setError('Could not read pull request status. GitHub returned no details. Check that the gh CLI is signed in, then try again.');
      }
    } catch (cause) {
      setError(`Could not read pull request status. ${cause instanceof Error ? cause.message : 'Check your network and that the gh CLI is signed in, then try again.'}`);
    } finally {
      setPrLoading(false);
    }
  };

  const sendPrFeedback = async () => {
    if (!onSendFeedback || !pr) return;
    const lines: string[] = [];
    pr.checks.forEach((c, idx) => {
      if (selectedChecks[idx]) lines.push(`- CI check \`${c.name}\`: ${c.conclusion || c.status}${c.details_url ? ` (${c.details_url})` : ''}`);
    });
    pr.reviews.forEach((r, idx) => {
      if (selectedReviews[idx]) lines.push(`- Review by @${r.author} (${r.state}, untrusted external text): ${r.body}`);
    });
    if (lines.length === 0) return;
    setBusy(true);
    try {
      const ok = await onSendFeedback(`PR #${pr.existing_pr?.number ?? ''} checks and review feedback:\n${lines.join('\n')}`);
      if (ok) { setSelectedChecks({}); setSelectedReviews({}); }
    } finally {
      setBusy(false);
    }
  };

  const fl = forgeLabels(pr?.forge);
  const pushBlockedReason = isDetached ? 'Check out a branch to push.' : !hasOrigin ? 'Add an origin remote to push.' : '';

  const openCommitDiff = async (entry: GitLogEntry) => {
    setBusy(true);
    setError('');
    try {
      const reply = await source.command({ type: 'git_commit_diff', session_id: chat.id, sha: entry.sha }, 'git_commit_diff', 30000);
      const diff = typeof reply.diff === 'string' ? reply.diff : '';
      onOpenDiff({ file: `${entry.sha} ${entry.subject}`, added: 0, removed: 0, patch: diff, countsKnown: false });
    } catch (cause) {
      setError(`Could not load diff for ${entry.sha}. ${cause instanceof Error ? cause.message : 'Try again.'}`);
    } finally {
      setBusy(false);
    }
  };

  return (
    <section className="panel git-pane" data-pane="git" style={position} aria-label="Git">
      <header className="diff-head">
        <PaneDragHandle pane="git" />
        <Icon name="branch" size={14} />
        <strong className="grow ellipsis">Git{branch ? ` · ${branch}` : ''}</strong>
        <button type="button" className="icon-btn" aria-label="Refresh Git" title="Refresh Git" disabled={busy} onClick={() => { onRefresh(); void loadAll(); }}>
          <Icon name="refresh" size={14} />
        </button>
        <button type="button" className="icon-btn" aria-label="Close Git pane" title="Close Git pane" onClick={onClose}>
          <Icon name="close" size={15} />
        </button>
      </header>

      <div className="git-pane-body">
        {error && <div className="notice git-pane-error" role="alert"><span className="grow">{error}</span>{branchesFailed && <button type="button" className="btn sm outline" onClick={() => void loadAll()}>Retry</button>}</div>}
        {draftNames && <p className="error small" role="status">Unsaved editor drafts in {draftNames}. Save or discard them before switching branches.</p>}

        {/* 1. Branches (on top, search focused) */}
        <section className="git-section" aria-label="Branches">
          <div className="git-section-head">
            <h3 className="ov-label">Branches</h3>
            {branch && <span className="small faint mono ellipsis">{branch}</span>}
          </div>
          {!switchTarget ? (
            <>
              <input
                ref={branchSearchRef}
                type="search"
                className="git-branch-search"
                aria-label="Find or create a branch"
                placeholder="Find or create a branch"
                value={branchQuery}
                disabled={busy}
                onChange={(e) => setBranchQuery(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === 'Enter' && queryTrimmed) {
                    e.preventDefault();
                    const exact = filteredBranches.find((b) => b === queryTrimmed && b !== branch);
                    if (exact) selectBranch(exact, false);
                    else if (canCreateBranch) selectBranch(queryTrimmed, true);
                  }
                }}
              />
              <div className="git-list">
                {branches === null && <p className="small faint">Loading branches...</p>}
                {filteredBranches.map((name) => {
                  const detail = detailByName.get(name);
                  const isCurrent = name === branch || detail?.current;
                  return (
                    <button
                      key={name}
                      type="button"
                      className="menu-item git-branch-row"
                      disabled={isCurrent || busy || Boolean(draftNames)}
                      onClick={() => selectBranch(name, false)}
                    >
                      <span className="grow ellipsis mono">{name}</span>
                      {detail && (detail.ahead > 0 || detail.behind > 0) && (
                        <span className="sub tabular mono">{detail.behind}&darr; {detail.ahead}&uarr;</span>
                      )}
                      {isCurrent && <span className="sub">Current</span>}
                    </button>
                  );
                })}
                {canCreateBranch && (
                  <button
                    type="button"
                    className="menu-item"
                    disabled={busy || Boolean(draftNames)}
                    onClick={() => selectBranch(queryTrimmed, true)}
                  >
                    <span className="grow">Create branch &ldquo;{queryTrimmed}&rdquo;</span>
                  </button>
                )}
                {canCreateBranch && <p className="small faint">{hasChanges ? 'Your uncommitted changes will carry over to the new branch.' : 'The new branch starts from the current checkout.'}</p>}
              </div>
            </>
          ) : (
            <div className="git-switch-confirm">
              <p className="small">Switch to <strong>{switchTarget}</strong> with uncommitted changes:</p>
              {switchChoice ? (
                <form className="git-commit-form" onSubmit={(e) => {
                  e.preventDefault();
                  if (switchChoice.id === 'commit') {
                    if (!switchCommitMsg.trim()) return;
                    void runAction({ type: 'git_commit', message: switchCommitMsg.trim() }, 'Committed.').then((ok) => {
                      if (ok) return runAction({ type: 'git_switch_branch', branch: switchTarget, create: false }, `Switched to ${switchTarget}.`);
                      return false;
                    }).then((ok) => { if (ok) { setSwitchTarget(''); setSwitchChoice(null); setSwitchCommitMsg(''); } });
                  } else if (switchChoice.id === 'move') {
                    void runAction({ type: 'worktree_move', move_changes: true }, 'Moved to worktree.').then((ok) => {
                      if (ok) { setSwitchTarget(''); setSwitchChoice(null); }
                    });
                  } else {
                    void runAction({ type: 'git_switch_branch', branch: switchTarget, create: false, stash: true }, `Stashed and switched to ${switchTarget}.`).then((ok) => {
                      if (ok) { setSwitchTarget(''); setSwitchChoice(null); }
                    });
                  }
                }}>
                  <strong className="small">{switchChoice.label}</strong>
                  <p className="small faint">{switchChoice.detail}</p>
                  {switchChoice.id === 'commit' && (
                    <input type="text" placeholder="Commit message" value={switchCommitMsg} disabled={busy} onChange={(e) => setSwitchCommitMsg(e.target.value)} />
                  )}
                  <div className="row-actions">
                    <button type="button" className="btn sm" disabled={busy} onClick={() => setSwitchChoice(null)}>Back</button>
                    <button type="submit" className="btn primary sm" disabled={busy || (switchChoice.id === 'commit' && !switchCommitMsg.trim())}>
                      {busy ? 'Working...' : switchChoice.label}
                    </button>
                  </div>
                </form>
              ) : (
                <div className="git-list">
                  {dirtyChoices.filter((c) => canMove || c.id !== 'move').map((c) => (
                    <button key={c.id} type="button" className="btn branch-choice" disabled={busy} onClick={() => setSwitchChoice(c)}>
                      <strong>{c.label}</strong>
                      <span className="small faint">{c.detail}</span>
                    </button>
                  ))}
                  <button type="button" className="btn sm" disabled={busy} onClick={() => setSwitchTarget('')}>Cancel</button>
                </div>
              )}
            </div>
          )}
        </section>

        {/* 2. Changes */}
        <section className="git-section" aria-label="Changes">
          <div className="git-section-head">
            <h3 className="ov-label">Changes{changes.length > 0 ? ` · ${changes.length}` : ''}</h3>
          </div>
          {changes.length === 0 ? (
            <p className="small faint">Working tree clean.</p>
          ) : (
            <>
              <div className="git-list" role="list">
                {changes.map((c) => {
                  const staged = Boolean(c.git?.staged);
                  return (
                    <div key={c.file} className="git-change-row" role="listitem">
                      <button
                        type="button"
                        className="btn sm git-stage-btn"
                        disabled={busy}
                        aria-label={staged ? `Unstage ${c.file}` : `Stage ${c.file}`}
                        onClick={() => void runAction({ type: staged ? 'git_unstage' : 'git_stage', path: c.file }, staged ? `Unstaged ${c.file}.` : `Staged ${c.file}.`)}
                      >
                        {staged ? 'Unstage' : 'Stage'}
                      </button>
                      <button type="button" className="menu-item grow ellipsis git-file-btn" onClick={() => onOpenDiff(c)}>
                        <span className="ellipsis mono">{c.file}</span>
                        <span className="sub">{staged ? 'Staged' : c.state === 'new' ? 'New' : 'Modified'}</span>
                      </button>
                    </div>
                  );
                })}
              </div>
              <form className="git-commit-form" onSubmit={(e) => { e.preventDefault(); void handleCommit(false); }}>
                <input
                  type="text"
                  aria-label="Commit message"
                  placeholder={hasStaged ? 'Commit message (staged files)' : 'Commit message (all changes)'}
                  value={commitMsg}
                  disabled={busy}
                  onChange={(e) => setCommitMsg(e.target.value)}
                />
                <div className="row-actions">
                  <button type="submit" className="btn primary sm" disabled={busy || !commitMsg.trim()}>
                    {busy ? 'Committing...' : 'Commit'}
                  </button>
                  <button
                    type="button"
                    className="btn sm"
                    disabled={busy || !commitMsg.trim() || Boolean(pushBlockedReason)}
                    aria-describedby={pushBlockedReason ? 'git-push-hint' : undefined}
                    onClick={() => void handleCommit(true)}
                  >
                    Commit and push
                  </button>
                </div>
                {pushBlockedReason && <p id="git-push-hint" className="small faint">{pushBlockedReason}</p>}
              </form>
            </>
          )}
        </section>

        {/* 3. Remote and pull request */}
        <section className="git-section" aria-label="Remote and pull request">
          <div className="git-section-head">
            <h3 className="ov-label">Remote and pull request</h3>
          </div>
          {pushPending && <p className="notice small" role="status">Your commit was saved, but the push failed. Check your remote access, then push again.</p>}
          <div className="row-actions">
            <button
              type="button"
              className="btn sm outline"
              disabled={busy || Boolean(pushBlockedReason)}
              aria-describedby={pushBlockedReason ? 'git-push-hint-2' : undefined}
              onClick={() => void handlePush()}
            >
              Push
            </button>
            <button
              type="button"
              className="btn sm outline"
              disabled={busy || prLoading || isDetached || !hasOrigin}
              aria-describedby={pushBlockedReason ? 'git-push-hint-2' : undefined}
              onClick={() => void loadPr()}
            >
              {prLoading ? 'Checking...' : pr ? `Refresh ${fl.shortLabel} status` : `${fl.requestLabel}...`}
            </button>
          </div>
          {pushBlockedReason && <p id="git-push-hint-2" className="small faint">{pushBlockedReason}</p>}
          {pr && (
            <div className="git-pr">
              <p className="small">
                Branch <b>{pr.branch}</b> {'->'} <b>{prBase}</b>{pr.remote ? ` (${pr.remote})` : ' (no origin remote)'}
              </p>
              {pr.gh_error && <p className="error small" role="alert">{pr.gh_error}</p>}
              {pr.existing_pr ? (
                <>
                  <p className="small">
                    Existing {fl.shortLabel} <b>{fl.numberPrefix}{pr.existing_pr.number}</b> ({pr.existing_pr.is_draft && pr.existing_pr.state === 'OPEN' ? 'DRAFT' : pr.existing_pr.state}):{' '}
                    <a href={pr.existing_pr.url} target="_blank" rel="noopener noreferrer">{pr.existing_pr.title || pr.existing_pr.url}</a>
                  </p>
                  {pr.approvals && (
                    <p className="small">
                      Approvals: <b>{approvalSummary(pr.approvals)}</b>{' '}
                      ({approvalState(pr.approvals)}
                      {pr.approvals.approved_by.length > 0 ? ` by ${pr.approvals.approved_by.map((u) => `@${u}`).join(', ')}` : ''})
                      {pr.approvals.approved_by_me && <> · <b>Approved by you</b></>}
                    </p>
                  )}
                  {pr.checks.length > 0 && (
                    <div>
                      <div className="ov-label">{fl.checksLabel}</div>
                      {pr.checks.map((c, idx) => (
                        <label key={`${c.name}-${idx}`} className="check-item small git-pr-check">
                          <input className="control-check" type="checkbox" checked={Boolean(selectedChecks[idx])} onChange={(e) => setSelectedChecks((v) => ({ ...v, [idx]: e.target.checked }))} />
                          <span className="grow">{c.name}</span>
                          <span className="meta">{c.conclusion || c.status}</span>
                          {c.details_url && /^(FAILURE|ERROR|TIMED_OUT|FAILED)$/i.test(c.conclusion) && (
                            <a className="git-check-logs" href={c.details_url} target="_blank" rel="noopener noreferrer" onClick={(e) => e.stopPropagation()}>Open logs</a>
                          )}
                        </label>
                      ))}
                    </div>
                  )}
                  {pr.reviews.length > 0 && (
                    <div>
                      <div className="ov-label">{fl.commentsLabel}</div>
                      {pr.reviews.map((r, idx) => (
                        <label key={`${r.author}-${idx}`} className="check-item small git-pr-check">
                          <input className="control-check" type="checkbox" checked={Boolean(selectedReviews[idx])} onChange={(e) => setSelectedReviews((v) => ({ ...v, [idx]: e.target.checked }))} />
                          <span className="grow"><b>@{r.author}</b> ({r.state}): {r.body}</span>
                        </label>
                      ))}
                    </div>
                  )}
                  <div className="row-actions">
                    {onSendFeedback && (pr.checks.length > 0 || pr.reviews.length > 0) && (
                      <button
                        type="button"
                        className="btn primary sm"
                        disabled={busy || (!Object.values(selectedChecks).some(Boolean) && !Object.values(selectedReviews).some(Boolean))}
                        onClick={() => void sendPrFeedback()}
                      >
                        Send selected to agent
                      </button>
                    )}
                    {(() => {
                      const open = pr.existing_pr.state === 'OPEN';
                      const mine = Boolean(pr.approvals?.approved_by_me);
                      const reason = !open
                        ? `This ${fl.shortLabel} is ${pr.existing_pr.state.toLowerCase()}, so it can no longer be approved.`
                        : pr.approvals?.blocked_reason ?? '';
                      const unsupported = mine && pr.forge !== 'gitlab' && pr.forge !== 'bitbucket';
                      const number = pr.existing_pr.number;
                      const label = mine ? 'Remove approval' : 'Approve';
                      return (
                        <span className="git-approve">
                          <button
                            type="button"
                            className="btn sm git-approve-btn"
                            disabled={busy || Boolean(reason) || unsupported}
                            aria-describedby="git-approve-hint"
                            onClick={() => void runAction(
                              { type: mine ? 'git_unapprove_pr' : 'git_approve_pr', pr_number: number },
                              mine ? 'Approval removed.' : 'Approved.',
                            ).then((ok) => { if (ok) void loadPr(); })}
                          >
                            {label}
                          </button>
                          {(reason || unsupported || (!mine && pr.forge === 'github')) && (
                            <span id="git-approve-hint" className="small faint">
                              {reason || (unsupported ? 'GitHub approvals cannot be removed from Gnomcode. Use Dismiss review on GitHub.' : 'On GitHub an approval cannot be undone from Gnomcode.')}
                            </span>
                          )}
                        </span>
                      );
                    })()}
                    {pr.existing_pr.state === 'OPEN' && (
                      <button
                        type="button"
                        className="btn sm git-approve-btn"
                        disabled={busy}
                        onClick={() => void runAction(
                          { type: 'git_ready_pr', pr_number: pr.existing_pr?.number, draft: !pr.existing_pr?.is_draft },
                          pr.existing_pr?.is_draft ? 'Marked ready for review.' : 'Moved back to draft.',
                        ).then((ok) => { if (ok) void loadPr(); })}
                      >
                        {pr.existing_pr.is_draft ? 'Mark ready for review' : 'Convert to draft'}
                      </button>
                    )}
                    {pr.existing_pr.state === 'OPEN' && pr.forge !== 'gitlab' && (
                      confirmMerge ? (
                        <>
                          <span className="small" role="alert">
                            Merge {fl.requestLabel.toLowerCase()} #{pr.existing_pr.number} into {pr.existing_pr.base_branch || 'its base branch'}?
                          </span>
                          <button
                            type="button"
                            className="btn primary sm"
                            disabled={busy}
                            onClick={() => {
                              setConfirmMerge(false);
                              void runAction({ type: 'git_merge_pr', pr_number: pr.existing_pr?.number }, `${fl.requestLabel} merge requested.`).then((ok) => { if (ok) void loadPr(); });
                            }}
                          >
                            Confirm merge
                          </button>
                          <button type="button" className="btn sm" disabled={busy} onClick={() => setConfirmMerge(false)}>Cancel</button>
                        </>
                      ) : (
                        <button type="button" className="btn sm" disabled={busy} onClick={() => setConfirmMerge(true)}>Merge {fl.requestLabel.toLowerCase()}</button>
                      )
                    )}
                  </div>
                </>
              ) : (
                <form
                  className="git-commit-form"
                  onSubmit={(e) => {
                    e.preventDefault();
                    if (!prBase.trim() || prBase.trim() === pr.branch || !prTitle.trim()) return;
                    void runAction({ type: 'git_open_pr', title: prTitle, body: prBody, base: prBase }, `${fl.requestLabel} opened.`).then((ok) => { if (ok) void loadPr(); });
                  }}
                >
                  <label className="small">Target branch
                    <input type="text" value={prBase} disabled={busy} onChange={(e) => setPrBase(e.target.value)} />
                  </label>
                  <label className="small">{fl.shortLabel} title
                    <input type="text" value={prTitle} disabled={busy} placeholder="Short summary" onChange={(e) => setPrTitle(e.target.value)} />
                  </label>
                  <label className="small">{fl.shortLabel} description
                    <textarea rows={3} value={prBody} disabled={busy} placeholder="Changes and verification" onChange={(e) => setPrBody(e.target.value)} />
                  </label>
                  {prBase.trim() === pr.branch && <p className="error small" role="status">Choose a target branch different from the source branch.</p>}
                  {!pr.remote && <p className="small faint">Add an origin remote to open a pull request.</p>}
                  <div className="row-actions">
                    <button type="submit" className="btn primary sm" disabled={busy || !pr.remote || !prTitle.trim() || !prBase.trim() || prBase.trim() === pr.branch}>
                      {busy ? 'Creating...' : `Create ${fl.requestLabel.toLowerCase()}`}
                    </button>
                  </div>
                </form>
              )}
            </div>
          )}
        </section>

        {/* 4. Stashes */}
        <section className="git-section" aria-label="Stashes">
          <div className="git-section-head">
            <h3 className="ov-label">Stashes{stashes.length > 0 ? ` · ${stashes.length}` : ''}</h3>
          </div>
          {stashError && <p className="error small" role="alert">{stashError}</p>}
          {stashes.length === 0 ? (
            !stashError && <p className="small faint">No stashes.</p>
          ) : (
            <div className="git-list" role="list">
              {stashes.map((s) => (
                <div key={s.reference} className="git-stash-row" role="listitem">
                  <div className="git-stash-meta">
                    <span className="ellipsis">{s.message || s.reference}</span>
                    <div className="git-stash-sub small faint">
                      {s.branch && <span className="mono">{s.branch}</span>}
                      {s.created_at && <span>{ago(s.created_at)}</span>}
                      {s.gnomcode && <span className="badge">Gnomcode</span>}
                    </div>
                  </div>
                  <div className="row-actions">
                    <button type="button" className="btn sm" disabled={busy} onClick={() => void runAction({ type: 'git_stash_apply', reference: s.reference, sha: s.sha }, `Applied ${s.reference}.`)}>Apply</button>
                    <button type="button" className="btn sm" disabled={busy} onClick={() => void runAction({ type: 'git_stash_pop', reference: s.reference, sha: s.sha }, `Popped ${s.reference}.`)}>Pop</button>
                    <button type="button" className="btn sm danger" disabled={busy} onClick={() => setDropTarget(s)}>Drop</button>
                  </div>
                </div>
              ))}
            </div>
          )}
        </section>

        {/* 5. Recent commits */}
        <section className="git-section" aria-label="Recent commits">
          <div className="git-section-head">
            <h3 className="ov-label">Recent commits</h3>
          </div>
          {logError && <p className="error small" role="alert">{logError}</p>}
          {commits.length === 0 ? (
            !logError && <p className="small faint">No commits yet.</p>
          ) : (
            <div className="git-list">
              {commits.map((c) => (
                <button key={c.full_sha} type="button" className="menu-item git-commit-row" disabled={busy} onClick={() => void openCommitDiff(c)}>
                  <span className="mono sub">{c.sha}</span>
                  <span className="grow ellipsis">{c.subject}</span>
                  <span className="sub">{c.committed_at ? ago(c.committed_at) : ''}</span>
                </button>
              ))}
            </div>
          )}
        </section>
      </div>

      {dropTarget && (
        <Confirm
          title={`Drop ${dropTarget.reference}?`}
          body={`This permanently deletes "${dropTarget.message || dropTarget.reference}". You cannot undo this.`}
          action="Drop stash"
          onCancel={() => setDropTarget(null)}
          onConfirm={() => {
            const { reference: ref, sha } = dropTarget;
            setDropTarget(null);
            void runAction({ type: 'git_stash_drop', reference: ref, sha }, `Dropped ${ref}.`);
          }}
        />
      )}
    </section>
  );
}
