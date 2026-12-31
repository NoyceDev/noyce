import { useCallback, useEffect, useMemo, useRef, useState, type CSSProperties } from 'react';
import { useKept } from '../data/kept';
import type { Change, Chat, GitBranch, GitBranchDetail, GitLogEntry, GitStashEntry, Reply, Source } from '../data/source';
import { commandReply } from '../data/source';
import { Confirm } from './Confirm';
import { GitConflicts } from './GitConflicts';
import { GitHunks } from './GitHunks';
import {
  authorshipText, discardFileText, forcePushText, hookPrompt, plural,
  type Authorship, type ForcePreview, type HookFailure, type PullResult, type RepoState,
} from './git-actions';
import { ago } from './format';
import { diffStats } from '../data/local';
import { Icon, Mark } from './Icon';
import { EmptyState } from './Primitives';
import { SkRows } from './Skeleton';
import { forgeLabels, type ForgeKind } from '../shell/forge';
import { PaneDragHandle } from './WorkspaceLayout';
import { buildFeedbackPrompt, threadLocation, type PrView, type ReviewThread } from './pr-review';
import type { CheckState } from './pr-loop-helpers';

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
  onOpenPr,
  onStashesCount,
  layoutControl,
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
  /** Opens the pull request in its own workspace tab. */
  onOpenPr?: (number: number) => void;
  onStashesCount?: (count: number) => void;
  layoutControl?: import('react').ReactNode;
  onToast: (m: string) => void;
  onClose: () => void;
}) {
  const branchSearchRef = useRef<HTMLInputElement>(null);
  const branchToggleRef = useRef<HTMLButtonElement>(null);
  // Branches starts collapsed: the list is long and most visits are for Changes or Push.
  const [branchesOpen, setBranchesOpen] = useState(false);
  const focusSearchOnOpen = useRef(false);
  const [branches, setBranches] = useKept<string[] | null>(source, `git branches ${chat.id}`, null);
  const [branchDetails, setBranchDetails] = useKept<GitBranchDetail[]>(source, `git branch details ${chat.id}`, []);
  const [checkoutDirty, setCheckoutDirty] = useState<boolean | null>(null);
  const [branchQuery, setBranchQuery] = useState('');
  const [switchTarget, setSwitchTarget] = useState('');
  const [switchChoice, setSwitchChoice] = useState<(typeof dirtyChoices)[number] | null>(null);
  const [switchCommitMsg, setSwitchCommitMsg] = useState('');
  const [stashes, setStashes] = useKept<GitStashEntry[] | null>(source, `git stashes ${chat.id}`, null);
  const [log, setCommits] = useKept<GitLogEntry[] | null>(source, `git log ${chat.id}`, null);
  const commits = log ?? [];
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
  // Review threads (file, line, hunk) for the existing pull request, read with pr_review_view.
  const [prThreads, setPrThreads] = useState<ReviewThread[]>([]);
  const [threadsError, setThreadsError] = useState('');
  const [selectedThreads, setSelectedThreads] = useState<Record<string, boolean>>({});
  const [prDraft, setPrDraft] = useState(false);
  const [confirmMerge, setConfirmMerge] = useState(false);
  const lastReason = useRef('');
  // Line staging, discard, pull, amend, force push, conflicts and hook failures.
  const [openLines, setOpenLines] = useState<string | null>(null);
  const [discardTarget, setDiscardTarget] = useState<Change | null>(null);
  const [repoState, setRepoState] = useState<RepoState | null>(null);
  const [hookFailure, setHookFailure] = useState<HookFailure | null>(null);
  const [hookSent, setHookSent] = useState(false);
  const [amendMode, setAmendMode] = useState(false);
  const [amendPushed, setAmendPushed] = useState('');
  const [written, setWritten] = useState<{ written: Authorship; staged: boolean } | null>(null);
  const [pullResult, setPullResult] = useState<PullResult | null>(null);
  const [forcePreview, setForcePreview] = useState<ForcePreview | null>(null);
  const [progress, setProgress] = useState('');

  const branch = worktreeBranch || gitBranch?.name || '';
  const isDetached = branch === 'HEAD (detached)' || branch === '';
  const hasChanges = checkoutDirty ?? changes.length > 0;
  // An empty list is a clean checkout only when Git was read: the branch comes with the same answer.
  const clean = changes.length === 0 && (Boolean(gitBranch) || checkoutDirty === false);
  const hasStaged = changes.some((c) => c.git?.staged);
  const canMove = !worktreeBranch;

  const draftFiles = useMemo(() => {
    if (!hasUnsavedFiles) return [] as string[];
    const prefix = `noyce-file-draft:${chat.workspace || chat.id}:`;
    try { return Object.keys(localStorage).filter((key) => key.startsWith(prefix)).map((key) => key.slice(prefix.length)); } catch { return []; }
  }, [chat.workspace, chat.id, hasUnsavedFiles]);
  const draftNames = draftFiles.length > 5 ? `${draftFiles.slice(0, 5).join(', ')} and ${draftFiles.length - 5} more` : draftFiles.join(', ');

  const loadAll = useCallback(async () => {
    setError('');
    setBranchesFailed(false);
    const [bRes, sRes, lRes, rRes] = await Promise.allSettled([
      source.command({ type: 'git_branches', session_id: chat.id }, 'git_branches'),
      source.command({ type: 'git_stashes', session_id: chat.id }, 'git_stashes'),
      source.command({ type: 'git_log', session_id: chat.id, limit: 20 }, 'git_log'),
      source.command({ type: 'git_repo_state', session_id: chat.id }, 'git_repo_state'),
    ]);
    // A desktop without this request leaves the panel as it was rather than showing an error.
    if (rRes.status === 'fulfilled') {
      const state = rRes.value.state as RepoState | undefined;
      setRepoState(state?.operation ? state : null);
    }
    if (bRes.status === 'fulfilled') {
      const list = Array.isArray(bRes.value.branches) ? bRes.value.branches.filter((x): x is string => typeof x === 'string') : [];
      setBranches(list);
      setCheckoutDirty(typeof bRes.value.dirty === 'boolean' ? bRes.value.dirty : null);
      setBranchDetails(Array.isArray(bRes.value.details) ? (bRes.value.details as GitBranchDetail[]) : []);
    } else {
      setBranches([]);
      setError(`Could not load branches. ${bRes.reason instanceof Error ? bRes.reason.message : 'Noyce did not answer.'} Your files are unchanged. Check that this workspace is a Git repository and the desktop is online, then press Retry.`);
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
  }, [source, chat.id, onStashesCount, setBranches, setBranchDetails, setStashes, setCommits]);

  useEffect(() => {
    void loadAll();
  }, [loadAll]);

  useEffect(() => {
    // Opening the pane lands on the collapsed Branches header, so Enter or Space opens the list.
    // Skipped on a phone, where focus would scroll the sheet for no gain.
    if (typeof window.matchMedia === 'function' && window.matchMedia('(max-width: 760px)').matches) return;
    branchToggleRef.current?.focus();
  }, [focusSearchSeq, chat.id]);

  useEffect(() => {
    if (!branchesOpen || !focusSearchOnOpen.current) return;
    focusSearchOnOpen.current = false;
    if (typeof window.matchMedia === 'function' && window.matchMedia('(max-width: 760px)').matches) return;
    branchSearchRef.current?.focus();
  }, [branchesOpen]);

  const toggleBranches = () => {
    focusSearchOnOpen.current = !branchesOpen;
    setBranchesOpen((v) => !v);
  };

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

  /** Runs one request, shows `working` while it runs, and reports the result or the reason. */
  const runRequest = async (
    req: Record<string, unknown>,
    fallback: string,
    working = 'Working...',
    replyType = 'git_action_ack',
    timeoutMs = 60000,
  ): Promise<Reply | null> => {
    setBusy(true);
    setProgress(working);
    setError('');
    try {
      const reply = await source.command({ ...req, session_id: chat.id }, replyType, timeoutMs);
      onToast(typeof reply.message === 'string' ? reply.message : fallback);
      onRefresh();
      await loadAll();
      return reply;
    } catch (cause) {
      const reason = cause instanceof Error ? cause.message : 'The desktop returned no error details.';
      lastReason.current = reason;
      const reply = commandReply(cause);
      // Refresh first: loading clears the error line, and the reason must stay visible.
      await loadAll();
      if (reply?.code === 'hook_failed') {
        setHookFailure({ hook: typeof reply.hook === 'string' ? reply.hook : 'commit', output: typeof reply.output === 'string' ? reply.output : '', message: reason });
        setHookSent(false);
        return null;
      }
      if (reply?.code === 'amend_pushed') {
        setAmendPushed(reason);
        return null;
      }
      if (reply?.code === 'conflicts' && reply.conflict && typeof reply.conflict === 'object') {
        setRepoState(reply.conflict as RepoState);
      }
      setError(reason);
      return null;
    } finally {
      setBusy(false);
      setProgress('');
    }
  };

  const runAction = async (req: Record<string, unknown>, fallback: string, working?: string): Promise<boolean> =>
    (await runRequest(req, fallback, working)) !== null;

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

  const handleAmend = async (allowPushed: boolean) => {
    if (busy) return;
    const ok = await runAction(
      { type: 'git_amend', message: commitMsg.trim() || null, staged_only: hasStaged || changes.length === 0, allow_pushed: allowPushed },
      'Amended the last commit.',
      'Amending the last commit...',
    );
    if (ok) { setCommitMsg(''); setWritten(null); setHookFailure(null); setAmendMode(false); }
  };

  const handleCommit = async (push: boolean) => {
    if (amendMode) { void handleAmend(false); return; }
    const trimmed = commitMsg.trim();
    if (!trimmed || busy) return;
    const ok = await runAction(
      { type: 'git_commit', message: trimmed, staged_only: hasStaged, push },
      push ? 'Committed and pushed.' : 'Committed.',
      push ? 'Committing and pushing...' : 'Committing...',
    );
    if (ok) { setCommitMsg(''); setWritten(null); setHookFailure(null); return; }
    // The commit itself landed; only the push failed. Keep the work, clear the box, offer Push.
    if (push && /push failed/i.test(lastReason.current)) {
      setCommitMsg('');
      setPushPending(true);
    }
  };

  const handlePush = async () => {
    const ok = await runAction({ type: 'git_push' }, 'Pushed to origin.', 'Pushing...');
    if (ok) setPushPending(false);
  };

  const handlePull = async () => {
    setPullResult(null);
    const reply = await runRequest({ type: 'git_pull' }, 'Pulled.', 'Pulling...', 'git_pull_result', 150000);
    if (reply?.pull && typeof reply.pull === 'object') setPullResult(reply.pull as PullResult);
  };

  const checkForcePush = async () => {
    setBusy(true);
    setProgress('Checking the remote before force pushing...');
    setError('');
    try {
      const reply = await source.command({ type: 'git_force_push_preview', session_id: chat.id }, 'git_force_push_preview', 90000);
      setForcePreview(reply.preview as ForcePreview);
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : 'Could not check the remote. Try again.');
    } finally {
      setBusy(false);
      setProgress('');
    }
  };

  const writeMessage = async () => {
    if (busy) return;
    setBusy(true);
    setProgress('Asking the agent to write a commit message. This can take up to a minute...');
    setError('');
    try {
      const reply = await source.command({ type: 'git_write_commit_message', session_id: chat.id }, 'git_commit_message', 70000);
      if (typeof reply.message === 'string') setCommitMsg(reply.message);
      setWritten({ written: reply.written as Authorship, staged: reply.staged === true });
    } catch (cause) {
      setError(`Could not write a commit message. ${cause instanceof Error ? cause.message : 'The desktop did not answer.'} Type one yourself, or try again.`);
    } finally {
      setBusy(false);
      setProgress('');
    }
  };

  const fixHookWithAgent = async () => {
    if (!onSendFeedback || !hookFailure) return;
    setBusy(true);
    try {
      if (await onSendFeedback(hookPrompt(hookFailure))) setHookSent(true);
      else setError('The agent did not take the message. Check the chat, then try again.');
    } finally {
      setBusy(false);
    }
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
    setPrThreads([]);
    setThreadsError('');
    setSelectedThreads({});
    try {
      const reply = await source.command({ type: 'git_pr_status', session_id: chat.id }, 'git_pr_status', 30000);
      const status = reply.pr as PrStatusData | undefined;
      if (status) {
        setPr(status);
        if (status.existing_pr?.base_branch) setPrBase(status.existing_pr.base_branch);
        if (status.existing_pr) void loadThreads(status.existing_pr.number);
      } else {
        setError('Could not read pull request status. GitHub returned no details. Check that the gh CLI is signed in, then try again.');
      }
    } catch (cause) {
      setError(`Could not read pull request status. ${cause instanceof Error ? cause.message : 'Check your network and that the gh CLI is signed in, then try again.'}`);
    } finally {
      setPrLoading(false);
    }
  };

  const loadThreads = async (number: number) => {
    try {
      const reply = await source.command({ type: 'pr_review_view', session_id: chat.id, number }, 'pr_review_view', 45000);
      const view = reply.pr as PrView | undefined;
      setPrThreads(view?.threads ?? []);
    } catch (cause) {
      setThreadsError(`Could not read the review threads. ${cause instanceof Error ? cause.message : 'Check your connection, then refresh.'}`);
    }
  };

  const openThreads = prThreads.filter((t) => !t.is_resolved);
  const anySelected = Object.values(selectedChecks).some(Boolean) || Object.values(selectedReviews).some(Boolean) || Object.values(selectedThreads).some(Boolean);

  const sendPrFeedback = async () => {
    if (!onSendFeedback || !pr) return;
    const checks = pr.checks.filter((_, idx) => selectedChecks[idx]).map((c) => ({
      name: c.name,
      state: (/^(FAILURE|ERROR|TIMED_OUT|FAILED|CANCELLED)$/i.test(c.conclusion) ? 'failed' : 'passed') as CheckState,
      conclusion: c.conclusion || c.status,
      details_url: c.details_url,
    }));
    const reviews = pr.reviews.filter((_, idx) => selectedReviews[idx]);
    const threads = openThreads.filter((t) => selectedThreads[t.id]);
    if (!checks.length && !reviews.length && !threads.length) return;
    const prompt = buildFeedbackPrompt({
      forge: pr.forge === 'gitlab' || pr.forge === 'bitbucket' ? pr.forge : 'github',
      number: pr.existing_pr?.number ?? null,
      branch: pr.branch,
      threads,
      reviews,
      checks,
      logs: {},
    });
    setBusy(true);
    try {
      const ok = await onSendFeedback(prompt);
      if (ok) { setSelectedChecks({}); setSelectedReviews({}); setSelectedThreads({}); }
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
      // The totals across every file the commit touched.
      const files = diffStats(diff);
      const added = files.reduce((sum, file) => sum + file.added, 0);
      const removed = files.reduce((sum, file) => sum + file.removed, 0);
      onOpenDiff({ file: `${entry.sha} ${entry.subject}`, added, removed, patch: diff });
    } catch (cause) {
      setError(`Could not load diff for ${entry.sha}. ${cause instanceof Error ? cause.message : 'Try again.'}`);
    } finally {
      setBusy(false);
    }
  };

  return (
    <section className="panel git-pane" data-pane="git" style={position} aria-label="Git">
      <header className="diff-head">
        {layoutControl || <PaneDragHandle pane="git" />}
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
        {busy && progress && <p className="git-progress small" role="status" aria-live="polite"><span className="git-progress-dot" aria-hidden="true" />{progress}</p>}
        {repoState?.operation && (
          <GitConflicts
            source={source}
            chatId={chat.id}
            state={repoState}
            onSendToAgent={onSendFeedback}
            onDone={(message) => { onToast(message); onRefresh(); void loadAll(); }}
            onState={setRepoState}
          />
        )}

        {/* 1. Branches: collapsed by default; the whole header toggles the search and list. */}
        <section className="git-section" aria-label="Branches">
          <h3 className="git-collapse-h">
            <button
              ref={branchToggleRef}
              type="button"
              className="git-collapse"
              aria-expanded={branchesOpen || Boolean(switchTarget)}
              aria-controls={branchesOpen || switchTarget ? 'git-branches-body' : undefined}
              onClick={toggleBranches}
            >
              <span className="git-collapse-chev" aria-hidden="true"><Icon name="chevronDown" size={14} /></span>
              <span className="git-collapse-label">Branches</span>
              <span className="git-collapse-current mono ellipsis grow" title={branch || branchDetails.find((d) => d.current)?.name || undefined}>{branch || branchDetails.find((d) => d.current)?.name || ''}</span>
            </button>
          </h3>
          {!(branchesOpen || switchTarget) ? null : <div id="git-branches-body" className="git-section">{!switchTarget ? (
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
                      <span className="grow ellipsis mono" title={name}>{name}</span>
                      {detail && (detail.ahead > 0 || detail.behind > 0) && (
                        <span className="sub tabular mono">{detail.behind}&darr; {detail.ahead}&uarr;</span>
                      )}
                      {isCurrent && <span className="sub">Current</span>}
                    </button>
                  );
                })}
                {branches !== null && !branchesFailed && filteredBranches.length === 0 && !canCreateBranch && <EmptyState size="inline" title={queryTrimmed ? 'No branch matches.' : 'No branches yet.'} />}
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
          )}</div>}
        </section>

        {/* 2. Changes */}
        <section className="git-section" aria-label="Changes">
          <div className="git-section-head">
            <h3 className="ov-label">Changes{changes.length > 0 ? ` · ${changes.length}` : ''}</h3>
          </div>
          {changes.length === 0 ? (
            clean ? <EmptyState size="inline" title="Working tree clean." />
              : checkoutDirty ? <p className="small faint">This checkout has changes that are not listed yet. Use Refresh to read them again.</p>
                : branches === null ? <SkRows n={1} icon={false} />
                  : <p className="small faint">Not known: the checkout could not be read.</p>
          ) : (
            <>
              <div className={`git-list${openLines ? ' has-open' : ''}`} role="list">
                {changes.map((c) => {
                  const staged = Boolean(c.git?.staged);
                  const linesOpen = openLines === c.file;
                  return (
                    <div key={c.file} className="git-change-item" role="listitem">
                      <div className="git-change-row">
                        <button
                          type="button"
                          className="btn sm git-stage-btn"
                          disabled={busy}
                          aria-label={staged ? `Unstage ${c.file}` : `Stage ${c.file}`}
                          onClick={() => void runAction({ type: staged ? 'git_unstage' : 'git_stage', path: c.file }, staged ? `Unstaged ${c.file}.` : `Staged ${c.file}.`)}
                        >
                          {staged ? 'Unstage' : 'Stage'}
                        </button>
                        <button type="button" className="menu-item grow ellipsis git-file-btn" title={c.file} onClick={() => onOpenDiff(c)}>
                          <span className="ellipsis mono">{c.file}</span>
                          <span className="sub">{staged ? (c.git?.unstaged ? 'Partly staged' : 'Staged') : c.state === 'new' ? 'New' : 'Modified'}</span>
                        </button>
                        <button
                          type="button"
                          className="icon-btn git-lines-btn"
                          aria-expanded={linesOpen}
                          aria-label={`${linesOpen ? 'Hide' : 'Choose'} lines of ${c.file}`}
                          title="Stage, unstage or discard single hunks and lines"
                          onClick={() => setOpenLines(linesOpen ? null : c.file)}
                        >
                          <span className="git-collapse-chev" aria-hidden="true"><Icon name="chevronDown" size={14} /></span>
                        </button>
                        <button
                          type="button"
                          className="icon-btn danger"
                          disabled={busy}
                          aria-label={`Discard changes to ${c.file}`}
                          title="Discard changes to this file"
                          onClick={() => setDiscardTarget(c)}
                        >
                          <Icon name="trash" size={15} />
                        </button>
                      </div>
                      {linesOpen && (
                        <GitHunks
                          source={source}
                          chatId={chat.id}
                          path={c.file}
                          disabled={busy}
                          onChanged={() => { onRefresh(); void loadAll(); }}
                          onToast={onToast}
                        />
                      )}
                    </div>
                  );
                })}
              </div>
            </>
          )}
          {hookFailure && (
            <div className="git-hook-fail" role="alert">
              <div className="git-section-head">
                <strong className="small">{hookFailure.message}</strong>
                <button type="button" className="icon-btn" aria-label="Dismiss" title="Dismiss" disabled={busy} onClick={() => { setHookFailure(null); setHookSent(false); }}><Icon name="close" size={15} /></button>
              </div>
              <pre className="git-hook-output" tabIndex={0} aria-label={`Output of the ${hookFailure.hook} hook`}>{hookFailure.output}</pre>
              {onSendFeedback && <div className="row-actions">
                <button type="button" className="btn primary sm" disabled={busy} onClick={() => void fixHookWithAgent()}>Fix with agent</button>
              </div>}
              {!onSendFeedback && <p className="small">This chat runs outside Noyce, so Noyce cannot send the hook output to its agent. Fix the problems yourself, or paste the output into the agent's own window, then commit again.</p>}
              {hookSent && <p className="small" role="status">Sent to the agent. When it says it is done, commit again.</p>}
            </div>
          )}
          {(changes.length > 0 || (amendMode && commits.length > 0)) && (
            <form className="git-commit-form" onSubmit={(e) => { e.preventDefault(); void handleCommit(false); }}>
              <textarea
                rows={2}
                aria-label="Commit message"
                placeholder={amendMode ? 'New message (leave empty to keep the current one)' : hasStaged ? 'Commit message (staged files)' : 'Commit message (all changes)'}
                value={commitMsg}
                disabled={busy}
                onChange={(e) => setCommitMsg(e.target.value)}
                onKeyDown={(e) => { if (e.key === 'Enter' && (e.ctrlKey || e.metaKey)) { e.preventDefault(); void handleCommit(false); } }}
              />
              {written && (() => {
                const said = authorshipText(written.written, written.staged);
                return (
                  <p className="small faint git-written" role="status">
                    <span className={`git-written-tag${written.written.source === 'template' ? ' template' : ''}`}>{said.tag}</span> {said.text}
                  </p>
                );
              })()}
              <div className="row-actions">
                <button type="submit" className="btn primary sm" disabled={busy || (!amendMode && !commitMsg.trim())}>
                  {amendMode ? 'Amend' : 'Commit'}
                </button>
                {!amendMode && (
                  <button
                    type="button"
                    className="btn sm"
                    disabled={busy || !commitMsg.trim() || Boolean(pushBlockedReason)}
                    aria-describedby={pushBlockedReason ? 'git-push-hint' : undefined}
                    onClick={() => void handleCommit(true)}
                  >
                    Commit and push
                  </button>
                )}
                {changes.length > 0 && (
                  <button type="button" className="btn ghost sm" disabled={busy} title="Ask this chat's agent to write a message from the changes" onClick={() => void writeMessage()}>
                    Write message
                  </button>
                )}
              </div>
              {commits.length > 0 && (
                <label className="check-item small git-amend-toggle">
                  <input className="control-check" type="checkbox" checked={amendMode} disabled={busy} onChange={(e) => setAmendMode(e.target.checked)} />
                  <span>Amend last commit{commits[0] ? <> (<span className="mono">{commits[0].sha}</span> {commits[0].subject})</> : null}</span>
                </label>
              )}
              {amendMode && <p className="small faint">Amend replaces the last commit with one that also has {hasStaged ? 'the staged changes' : changes.length > 0 ? 'all current changes' : 'no new changes'}{commitMsg.trim() ? ' and the new message' : ''}.</p>}
              {pushBlockedReason && !amendMode && <p id="git-push-hint" className="small faint">{pushBlockedReason}</p>}
            </form>
          )}
          {changes.length === 0 && !amendMode && commits.length > 0 && (
            <button type="button" className="btn ghost sm git-amend-open" disabled={busy} onClick={() => setAmendMode(true)}>Edit the last commit message</button>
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
              disabled={busy || Boolean(pushBlockedReason) || Boolean(repoState?.operation)}
              aria-describedby={pushBlockedReason ? 'git-push-hint-2' : undefined}
              title="Fetch the tracked branch and bring its commits in, rebasing or merging as your git config says"
              onClick={() => void handlePull()}
            >
              Pull
            </button>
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
          {pullResult && (
            <div className="git-pull-result" role="status">
              <div className="git-section-head">
                <p className="small">{pullResult.message}</p>
                <button type="button" className="icon-btn" aria-label="Dismiss" title="Dismiss" onClick={() => setPullResult(null)}><Icon name="close" size={15} /></button>
              </div>
              {pullResult.incoming.length > 0 && (
                <ul className="git-incoming" aria-label="Commits that came in">
                  {pullResult.incoming.map((c) => (
                    <li key={c.sha} className="small">
                      <span className="mono sub">{c.sha}</span> <span className="ellipsis">{c.subject}</span> <span className="sub">{c.author}</span>
                    </li>
                  ))}
                </ul>
              )}
              {pullResult.incoming_count > pullResult.incoming.length && <p className="small faint">And {plural(pullResult.incoming_count - pullResult.incoming.length, 'more commit')}.</p>}
            </div>
          )}
          {!pushBlockedReason && (
            <div className="git-force">
              <button
                type="button"
                className="btn sm danger git-force-btn"
                disabled={busy || Boolean(repoState?.operation)}
                title="Replace the remote branch with yours. Noyce checks the remote first and refuses if someone pushed since."
                onClick={() => void checkForcePush()}
              >
                Force push...
              </button>
              <span className="small faint">Only after an amend or rebase. Checks the remote first.</span>
            </div>
          )}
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
                    {onOpenPr && <>{' '}<button type="button" className="btn ghost sm git-pr-open-tab" onClick={() => onOpenPr(pr.existing_pr!.number)} title="Read the diff, threads and checks, reply, resolve and review in a workspace tab">Open in tab</button></>}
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
                  {threadsError && <p className="small faint" role="status">{threadsError}</p>}
                  {openThreads.length > 0 && (
                    <div>
                      <div className="ov-label">Open review threads</div>
                      {openThreads.map((t) => (
                        <label key={t.id} className="check-item small git-pr-check git-pr-thread">
                          <input className="control-check" type="checkbox" checked={Boolean(selectedThreads[t.id])} onChange={(e) => setSelectedThreads((v) => ({ ...v, [t.id]: e.target.checked }))} />
                          <span className="grow">
                            <span className="mono git-pr-thread-loc">{threadLocation(t)}</span>{' '}
                            {t.comments[0] && <><b>@{t.comments[0].author}</b>: {t.comments[0].body.split('\n')[0]}</>}
                            {t.comments.length > 1 && <span className="faint"> ({t.comments.length - 1} {t.comments.length === 2 ? 'reply' : 'replies'})</span>}
                          </span>
                        </label>
                      ))}
                      {prThreads.length > openThreads.length && <p className="small faint">{prThreads.length - openThreads.length} resolved {prThreads.length - openThreads.length === 1 ? 'thread is' : 'threads are'} hidden. Open the {fl.shortLabel} in a tab to see them.</p>}
                    </div>
                  )}
                  <div className="row-actions">
                    {onSendFeedback && (pr.checks.length > 0 || pr.reviews.length > 0 || openThreads.length > 0) && (
                      <button
                        type="button"
                        className="btn primary sm"
                        disabled={busy || !anySelected}
                        title="Sends the selected items with file, line and diff context, marked as text written by other people"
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
                              {reason || (unsupported ? 'GitHub approvals cannot be removed from Noyce. Use Dismiss review on GitHub.' : 'On GitHub an approval cannot be undone from Noyce.')}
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
                    void runAction({ type: 'git_open_pr', title: prTitle, body: prBody, base: prBase, draft: prDraft }, `${prDraft ? 'Draft ' + fl.requestLabel.toLowerCase() : fl.requestLabel} opened.`).then((ok) => { if (ok) void loadPr(); });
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
                  <label className="check-item small">
                    <input className="control-check" type="checkbox" checked={prDraft} disabled={busy} onChange={(e) => setPrDraft(e.target.checked)} />
                    <span>Create as draft{pr.forge === 'gitlab' ? ' (adds "Draft:" to the title)' : ''}. Reviewers are not asked until you mark it ready.</span>
                  </label>
                  {prBase.trim() === pr.branch && <p className="error small" role="status">Choose a target branch different from the source branch.</p>}
                  {!pr.remote && <p className="small faint">Add an origin remote to open a pull request.</p>}
                  <div className="row-actions">
                    <button type="submit" className="btn primary sm" disabled={busy || !pr.remote || !prTitle.trim() || !prBase.trim() || prBase.trim() === pr.branch}>
                      {busy ? 'Creating...' : `Create ${prDraft ? 'draft ' : ''}${fl.requestLabel.toLowerCase()}`}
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
            <h3 className="ov-label">Stashes{stashes?.length ? ` · ${stashes.length}` : ''}</h3>
          </div>
          {stashError && <p className="error small" role="alert">{stashError}</p>}
          {!stashes?.length ? (
            !stashError && (stashes ? <EmptyState size="inline" title="No stashes." /> : <SkRows n={1} icon={false} />)
          ) : (
            <div className="git-list" role="list">
              {stashes.map((s) => (
                <div key={s.reference} className="git-stash-row" role="listitem">
                  <div className="git-stash-meta">
                    <span className="ellipsis">{s.message || s.reference}</span>
                    <div className="git-stash-sub small faint">
                      {s.branch && <span className="mono">{s.branch}</span>}
                      {s.created_at && <span>{ago(s.created_at)}</span>}
                      {s.noyce && <span className="stash-noyce" title="Saved by Noyce"><Mark size={12} /></span>}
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
            !logError && (log ? <EmptyState size="inline" title="No commits yet." /> : <SkRows n={3} icon={false} />)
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

      {discardTarget && (() => {
        const text = discardFileText(discardTarget);
        return (
          <Confirm
            title={text.title}
            body={text.body}
            action={text.action}
            onCancel={() => setDiscardTarget(null)}
            onConfirm={() => {
              const target = discardTarget;
              setDiscardTarget(null);
              if (openLines === target.file) setOpenLines(null);
              void runAction({ type: 'git_discard_file', path: target.file, old_path: target.git?.oldPath ?? null }, `Discarded ${target.file}.`, 'Discarding...');
            }}
          />
        );
      })()}
      {amendPushed && (
        <Confirm
          title="Amend a commit that is already pushed?"
          body={amendPushed}
          action="Amend anyway"
          onCancel={() => setAmendPushed('')}
          onConfirm={() => { setAmendPushed(''); void handleAmend(true); }}
        />
      )}
      {forcePreview && (
        <Confirm
          title={`Force push ${forcePreview.branch} to ${forcePreview.upstream}?`}
          body={forcePushText(forcePreview)}
          action="Force push"
          onCancel={() => setForcePreview(null)}
          onConfirm={() => {
            const expected = forcePreview.expected;
            setForcePreview(null);
            void runAction({ type: 'git_force_push', expected }, 'Force pushed.', 'Force pushing...');
          }}
        >
          {forcePreview.replaced.length > 0 && (
            <ul className="git-incoming git-replaced" aria-label={`Commits removed from ${forcePreview.upstream}`}>
              {forcePreview.replaced.map((c) => (
                <li key={c.sha} className="small"><span className="mono sub">{c.sha}</span> <span className="ellipsis">{c.subject}</span> <span className="sub">{c.author}</span></li>
              ))}
              {forcePreview.replaced_count > forcePreview.replaced.length && <li className="small faint">And {plural(forcePreview.replaced_count - forcePreview.replaced.length, 'more commit')}.</li>}
            </ul>
          )}
        </Confirm>
      )}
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
