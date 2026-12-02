import { useEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import { createPortal } from 'react-dom';
import type { Change, Chat, GitBranch, Source } from '../data/source';
import { BranchPicker } from './BranchPicker';
import { Icon } from '../ui/Icon';
import { forgeLabels, type ForgeKind } from './forge';
import { collectSessionSources } from './sources';

type GitActionPanel = 'commit' | 'move' | 'env' | null;

interface PrCheck { name: string; status: string; conclusion: string; details_url: string }
interface PrReview { author: string; state: string; body: string }
interface PrApprovals {
  approved: boolean;
  approved_count: number;
  approvals_required: number;
  approved_by: string[];
}
interface PrStatusData {
  forge?: ForgeKind;
  branch: string;
  remote: string | null;
  dirty: boolean;
  existing_pr: { number: number; url: string; state: string; title: string; base_branch: string } | null;
  approvals?: PrApprovals | null;
  checks: PrCheck[];
  reviews: PrReview[];
  gh_error: string | null;
}

export function SessionToolbar({
  source,
  chat,
  messages,
  changes,
  gitBranch,
  worktreeBranch,
  hasOrigin: hasOriginProp,
  hasUnsavedFiles = false,
  onOpenDiff,
  onOpenSources,
  onOpenTerminal,
  previewPorts,
  onSendFeedback,
  onRefresh,
  onToast,
}: {
  source: Source;
  chat: Chat;
  messages: { role: string; text: string }[] | null;
  changes: Change[];
  gitBranch: GitBranch | null;
  worktreeBranch: string | null;
  hasOrigin?: boolean;
  hasUnsavedFiles?: boolean;
  onOpenDiff: (c: Change) => void;
  onOpenSources: () => void;
  onOpenTerminal: () => void;
  previewPorts?: ReactNode;
  onSendFeedback?: (text: string) => Promise<boolean>;
  onRefresh: () => void;
  onToast: (m: string) => void;
}) {
  const [menuOpen, setMenuOpen] = useState(false);
  const [panel, setPanel] = useState<GitActionPanel>(null);
  const [prOpen, setPrOpen] = useState(false);
  const [prStatus, setPrStatus] = useState<PrStatusData | null>(null);
  const [confirmMerge, setConfirmMerge] = useState(false);
  const [prTitle, setPrTitle] = useState('');
  const [prBody, setPrBody] = useState('');
  const [prBase, setPrBase] = useState('main');
  const [selectedChecks, setSelectedChecks] = useState<Record<number, boolean>>({});
  const [selectedReviews, setSelectedReviews] = useState<Record<number, boolean>>({});
  const [commitMsg, setCommitMsg] = useState('');
  const [pickerOpen, setPickerOpen] = useState(false);
  const pickerTrigger = useRef<HTMLButtonElement | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const wrapRef = useRef<HTMLDivElement>(null);
  const gitButton = useRef<HTMLButtonElement>(null);
  const prDialog = useRef<HTMLDivElement>(null);
  const closePr = () => { setPrOpen(false); gitButton.current?.focus(); };

  // Close open menus and reset transient inputs on session/context switch.
  useEffect(() => {
    setMenuOpen(false);
    setPanel(null);
    setPrOpen(false);
    setPrStatus(null);
    setError('');
    setCommitMsg('');
    setPickerOpen(false);
  }, [chat.id]);

  useEffect(() => {
    if (!prOpen) return;
    const onKey = (e: KeyboardEvent) => { if (e.key === 'Escape') closePr(); };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [prOpen]);

  // Focus the first field once the status has loaded (or the close button while it loads).
  useEffect(() => {
    if (!prOpen) return;
    const dialog = prDialog.current;
    (dialog?.querySelector<HTMLElement>('input, textarea') ?? dialog?.querySelector<HTMLElement>('button'))?.focus();
  }, [prOpen, prStatus]);

  useEffect(() => {
    if (!menuOpen) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        setMenuOpen(false);
        setPanel(null);
      }
    };
    const onPointer = (e: PointerEvent) => {
      if (!wrapRef.current?.contains(e.target as Node)) {
        setMenuOpen(false);
        setPanel(null);
      }
    };
    window.addEventListener('keydown', onKey);
    window.addEventListener('pointerdown', onPointer);
    return () => {
      window.removeEventListener('keydown', onKey);
      window.removeEventListener('pointerdown', onPointer);
    };
  }, [menuOpen]);

  const branch = worktreeBranch || gitBranch?.name || '';
  const hasOrigin = hasOriginProp ?? Boolean(gitBranch?.upstream);
  const isDirty = changes.length > 0;
  // File editor drafts live in localStorage (see FileView); name them so a blocked switch is explainable.
  const draftFiles = useMemo(() => {
    if (!pickerOpen) return [] as string[];
    const prefix = `gnomcode-file-draft:${chat.workspace || chat.id}:`;
    try { return Object.keys(localStorage).filter((key) => key.startsWith(prefix)).map((key) => key.slice(prefix.length)); } catch { return []; }
  }, [pickerOpen, chat.workspace, chat.id, hasUnsavedFiles]);
  const draftNames = draftFiles.length > 5 ? `${draftFiles.slice(0, 5).join(', ')} and ${draftFiles.length - 5} more` : draftFiles.join(', ');
  const isDetached = branch === 'HEAD (detached)' || branch === '';
  const added = changes.reduce((sum, c) => sum + c.added, 0);
  const removed = changes.reduce((sum, c) => sum + c.removed, 0);
  const countsKnown = changes.every((change) => change.countsKnown !== false);
  const sourcesCount = collectSessionSources(messages || []).length;
  const repoLabel = chat.project || (chat.workspace ? chat.workspace.split(/[\\/]/).filter(Boolean).pop() : 'Workspace');

  const openBranchPicker = (event: React.MouseEvent<HTMLButtonElement>) => {
    pickerTrigger.current = menuOpen ? gitButton.current : event.currentTarget;
    setMenuOpen(false);
    setPanel(null);
    setError('');
    setPickerOpen(true);
  };

  const openPrDialog = async () => {
    setMenuOpen(false);
    setPanel(null);
    setPrOpen(true);
    setConfirmMerge(false);
    setPrStatus(null);
    setPrTitle('');
    setPrBody('');
    setPrBase('main');
    setBusy(true);
    setError('');
    setSelectedChecks({});
    setSelectedReviews({});
    try {
      const reply = await source.command({ type: 'git_pr_status', session_id: chat.id }, 'git_pr_status', 30000);
      const pr = reply.pr as PrStatusData | undefined;
      if (pr) {
        setPrStatus(pr);
        if (pr.existing_pr?.base_branch) setPrBase(pr.existing_pr.base_branch);
      }
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : 'Could not inspect PR status.');
    } finally {
      setBusy(false);
    }
  };

  const sendSelectedPrFeedback = async () => {
    if (!onSendFeedback || !prStatus) return;
    const lines: string[] = [];
    prStatus.checks.forEach((c, idx) => {
      if (selectedChecks[idx]) {
        lines.push(`- CI check \`${c.name}\`: ${c.conclusion || c.status}${c.details_url ? ` (${c.details_url})` : ''}`);
      }
    });
    prStatus.reviews.forEach((r, idx) => {
      if (selectedReviews[idx]) {
        lines.push(`- Review by @${r.author} (${r.state}, untrusted external text): ${r.body}`);
      }
    });
    if (lines.length === 0) return;
    setBusy(true);
    setError('');
    try {
      const ok = await onSendFeedback(`PR #${prStatus.existing_pr?.number ?? ''} checks and review feedback:\n${lines.join('\n')}`);
      if (ok) closePr();
    } finally {
      setBusy(false);
    }
  };

  const runGit = async (req: Record<string, unknown>, fallbackMsg: string): Promise<boolean> => {
    setBusy(true);
    setError('');
    try {
      const reply = await source.command(req, 'git_action_ack', 60000);
      const msg = typeof reply.message === 'string' ? reply.message : fallbackMsg;
      const url = typeof reply.url === 'string' ? ` ${reply.url}` : '';
      onToast(`${msg}${url}`);
      setMenuOpen(false);
      setPanel(null);
      setCommitMsg('');
      onRefresh();
      return true;
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : 'Git action failed.');
      return false;
    } finally {
      setBusy(false);
    }
  };

  return (
    <div ref={wrapRef} className="session-toolbar" role="region" aria-label="Session Git and Sources">
      <div className="st-left">
        <span className="st-repo ellipsis" title={chat.workspace || repoLabel}>
          <Icon name="folder" size={14} />
          <span className="ellipsis">{repoLabel}</span>
        </span>
        {branch ? (
          <button type="button" className="btn sm st-branch ellipsis" aria-label={`Switch branch, current ${branch}`} aria-haspopup="dialog" aria-expanded={pickerOpen} disabled={busy} onClick={openBranchPicker} title={gitBranch?.upstream ? `Tracks ${gitBranch.upstream}` : branch}>
            <Icon name="branch" size={13} />
            <span className="ellipsis">{branch}</span><Icon name="chevronDown" size={12} />
          </button>
        ) : (
          <span className="st-branch faint">No branch</span>
        )}
        {changes.length > 0 && (
          <button
            type="button"
            className="btn sm st-diff-btn"
            aria-label={`View ${changes.length} changed files${countsKnown ? ` (+${added} -${removed})` : ' (line counts unavailable)'}`}
            onClick={() => onOpenDiff(changes[0])}
          >
            {countsKnown ? <><span className="add">+{added}</span><span className="del">-{removed}</span></> : <span>{changes.length} files</span>}
          </button>
        )}
        <button type="button" className="btn sm" onClick={onOpenSources}>
          <Icon name="attach" size={13} />
          Sources{sourcesCount > 0 ? ` (${sourcesCount})` : ''}
        </button>
      </div>

      <div className="st-right">
        {previewPorts}
        {gitBranch?.upstream && (
          <button
            type="button"
            className="btn sm st-sync"
            disabled={busy}
            aria-label={`Sync with ${gitBranch.upstream}: ${gitBranch.behind} to pull, ${gitBranch.ahead} to push`}
            title={`Sync with ${gitBranch.upstream}: fetch, then pull ${gitBranch.behind} and push ${gitBranch.ahead} commit(s)${isDirty && gitBranch.behind > 0 ? '. You have uncommitted changes; if they overlap the incoming commits the pull will stop. Commit or stash first.' : ''}`}
            onClick={() => void runGit({ type: 'git_sync', session_id: chat.id }, 'Synced.')}
          >
            <svg width="13" height="13" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true" className={busy ? 'spin' : undefined}>
              <path d="M13.5 6.5A5.5 5.5 0 0 0 3.2 4.6M2.5 9.5a5.5 5.5 0 0 0 10.3 1.9" />
              <path d="M3 2v3h3M13 14v-3h-3" />
            </svg>
            <span className="tabular">{gitBranch.behind}&darr; {gitBranch.ahead}&uarr;</span>
          </button>
        )}
        <button
          ref={gitButton}
          type="button"
          className="btn sm"
          aria-haspopup="menu"
          aria-expanded={menuOpen}
          onClick={() => {
            setMenuOpen((v) => !v);
            setError('');
          }}
        >
          <Icon name="branch" size={13} />
          Git
          <Icon name="chevronDown" size={12} />
        </button>

        {menuOpen && <div className="menu-backdrop sheet-only" aria-hidden="true" onPointerDown={() => { setMenuOpen(false); setPanel(null); }} />}
        {menuOpen && (
          <div className="menu st-menu" role="menu" aria-label="Session Git actions">
            <div className="label menu-head sheet-only"><span className="grow">Git</span><button type="button" className="menu-close" aria-label="Close menu" onClick={() => { setMenuOpen(false); setPanel(null); gitButton.current?.focus(); }}><Icon name="close" size={16} /></button></div>
            <button
              type="button"
              role="menuitem"
              className="menu-item"
              disabled={!isDirty || busy}
              title={!isDirty ? 'No uncommitted changes' : undefined}
              onClick={() => { setPanel(panel === 'commit' ? null : 'commit'); setError(''); }}
            >
              <span className="grow">Commit...</span>
              {!isDirty && <span className="sub">Clean</span>}
            </button>

            <button
              type="button"
              role="menuitem"
              className="menu-item"
              disabled={isDetached || !hasOrigin || busy}
              title={isDetached ? 'Detached HEAD' : !hasOrigin ? 'No origin remote configured' : undefined}
              onClick={() => void runGit({ type: 'git_push', session_id: chat.id }, 'Pushed to origin.')}
            >
              <span className="grow">Push</span>
              {!hasOrigin && <span className="sub">No origin</span>}
            </button>

            <button
              type="button"
              role="menuitem"
              className="menu-item"
              disabled={busy}
              onClick={openBranchPicker}
            >
              <span className="grow">Switch branch...</span>
            </button>

            <button
              type="button"
              role="menuitem"
              className="menu-item"
              disabled={isDetached || !hasOrigin || busy}
              title={!hasOrigin ? 'No origin remote configured' : undefined}
              onClick={() => void openPrDialog()}
            >
              <span className="grow">Create pull request...</span>
              {!hasOrigin && <span className="sub">No origin</span>}
            </button>

            <hr />

            <button
              type="button"
              role="menuitem"
              className="menu-item"
              disabled={Boolean(worktreeBranch) || busy}
              title={worktreeBranch ? 'Already running in a worktree' : undefined}
              onClick={() => { setPanel(panel === 'move' ? null : 'move'); setError(''); }}
            >
              <span className="grow">Move to worktree...</span>
              {worktreeBranch && <span className="sub">Active</span>}
            </button>

            <button
              type="button"
              role="menuitem"
              className="menu-item"
              onClick={() => { setPanel(panel === 'env' ? null : 'env'); setError(''); }}
            >
              <span className="grow">Environment</span>
            </button>

            {panel === 'commit' && (
              <form
                className="st-subpanel"
                onSubmit={(e) => {
                  e.preventDefault();
                  void runGit({ type: 'git_commit', session_id: chat.id, message: commitMsg }, 'Committed.');
                }}
              >
                <p className="small">Commits all {changes.length} changed file{changes.length === 1 ? '' : 's'}, including new ones:</p>
                <ul className="small" aria-label="Files to commit" style={{ margin: 0, paddingLeft: 16, maxHeight: 96, overflowY: 'auto' }}>
                  {changes.slice(0, 8).map((c) => <li key={c.file} className="ellipsis" title={c.file}>{c.file}</li>)}
                  {changes.length > 8 && <li>and {changes.length - 8} more</li>}
                </ul>
                <label htmlFor="st-commit-msg" className="sr">Commit message</label>
                <input
                  id="st-commit-msg"
                  type="text"
                  autoFocus
                  placeholder="Commit message"
                  value={commitMsg}
                  onChange={(e) => setCommitMsg(e.target.value)}
                />
                <div className="row-actions">
                  <button type="button" className="btn sm" onClick={() => setPanel(null)}>Cancel</button>
                  <button type="submit" className="btn primary sm" disabled={!commitMsg.trim() || busy}>
                    {busy ? 'Committing...' : 'Commit'}
                  </button>
                </div>
              </form>
            )}

            {panel === 'move' && (
              <div className="st-subpanel">
                <p className="small">
                  Creates an isolated branch and worktree from this repo. Uncommitted changes stay in the main folder; stop any live agent before resuming in the worktree.
                </p>
                <div className="row-actions">
                  <button type="button" className="btn sm" onClick={() => setPanel(null)}>Cancel</button>
                  <button
                    type="button"
                    className="btn primary sm"
                    disabled={busy}
                    onClick={() => void runGit({ type: 'worktree_move', session_id: chat.id }, 'Moved to worktree.')}
                  >
                    {busy ? 'Moving...' : 'Move & resume'}
                  </button>
                </div>
              </div>
            )}

            {panel === 'env' && (
              <div className="st-subpanel">
                <p className="small">Target: {chat.workspace?.startsWith('\\\\wsl') ? 'WSL' : 'This computer'}</p>
                {chat.workspace && <p className="small ellipsis" title={chat.workspace}>Path: {chat.workspace}</p>}
                <div className="row-actions">
                  <button type="button" className="btn sm" onClick={() => { setMenuOpen(false); setPanel(null); onOpenTerminal(); }}>
                    Open terminal
                  </button>
                </div>
              </div>
            )}

            {error && <p className="error small" role="alert" style={{ padding: '6px 10px' }}>{error}</p>}
          </div>
        )}
      </div>

      {pickerOpen && (
        <BranchPicker
          source={source}
          sessionId={chat.id}
          branch={branch}
          dirty={isDirty}
          drafts={draftNames || (hasUnsavedFiles ? 'a file editor' : '')}
          canMove={!worktreeBranch}
          onSuccess={(message) => { onToast(message); onRefresh(); }}
          onClose={() => { setPickerOpen(false); pickerTrigger.current?.focus(); }}
        />
      )}
      {prOpen && createPortal(
        (() => {
          const fl = forgeLabels(prStatus?.forge);
          return (
        <div className="modal-backdrop" onPointerDown={(e) => { if (e.target === e.currentTarget) closePr(); }}>
          <div ref={prDialog} className="modal browser" role="dialog" aria-modal="true" aria-labelledby="pr-dialog-title">
            <header className="diff-head">
              <h2 id="pr-dialog-title" className="grow">{fl.requestLabel} &amp; CI review</h2>
              <button type="button" className="icon-btn" aria-label={`Close ${fl.requestLabel.toLowerCase()} dialog`} onClick={closePr}>
                <Icon name="close" size={16} />
              </button>
            </header>
            <div style={{ padding: 14, overflowY: 'auto', display: 'flex', flexDirection: 'column', gap: 'var(--s3)' }}>
              {prStatus ? (
                <>
                  <p className="small">
                    Branch <b>{prStatus.branch}</b> {'->'} <b>{prBase}</b>
                    {prStatus.remote ? ` (${prStatus.remote})` : ' (no origin remote)'}
                  </p>
                  {prStatus.gh_error && <p className="error small" role="alert">{prStatus.gh_error}</p>}
                  {prStatus.existing_pr ? (
                    <>
                      <p className="small">
                        Existing {fl.shortLabel} <b>{fl.numberPrefix}{prStatus.existing_pr.number}</b> ({prStatus.existing_pr.state}):{' '}
                        <a href={prStatus.existing_pr.url} target="_blank" rel="noopener noreferrer">{prStatus.existing_pr.title || prStatus.existing_pr.url}</a>
                      </p>
                      {prStatus.approvals && (
                        <p className="small">
                          Approvals: <b>{prStatus.approvals.approved_count}{prStatus.approvals.approvals_required ? ` / ${prStatus.approvals.approvals_required}` : ''}</b>{' '}
                          ({prStatus.approvals.approved ? 'Approved' : 'Pending'}
                          {prStatus.approvals.approved_by.length > 0 ? ` by ${prStatus.approvals.approved_by.map((u) => `@${u}`).join(', ')}` : ''})
                        </p>
                      )}
                      {prStatus.checks.length > 0 && (
                        <div>
                          <div className="ov-label">{fl.checksLabel}</div>
                          {prStatus.checks.map((c, idx) => (
                            <label key={`${c.name}-${idx}`} className="check-item small" style={{ display: 'flex', gap: 8, alignItems: 'center', padding: '4px 0' }}>
                              <input className="control-check" type="checkbox" checked={Boolean(selectedChecks[idx])} onChange={(e) => setSelectedChecks((s) => ({ ...s, [idx]: e.target.checked }))} />
                              <span className="grow">{c.name}</span>
                              <span className="meta">{c.conclusion || c.status}</span>
                            </label>
                          ))}
                        </div>
                      )}
                      {prStatus.reviews.length > 0 && (
                        <div>
                          <div className="ov-label">{fl.commentsLabel}</div>
                          {prStatus.reviews.map((r, idx) => (
                            <label key={`${r.author}-${idx}`} className="check-item small" style={{ display: 'flex', gap: 8, alignItems: 'flex-start', padding: '4px 0' }}>
                              <input className="control-check" type="checkbox" checked={Boolean(selectedReviews[idx])} onChange={(e) => setSelectedReviews((s) => ({ ...s, [idx]: e.target.checked }))} />
                              <span className="grow"><b>@{r.author}</b> ({r.state}): {r.body}</span>
                            </label>
                          ))}
                        </div>
                      )}
                      <div className="row-actions" style={{ flexWrap: 'wrap', gap: 8 }}>
                        {onSendFeedback && (prStatus.checks.length > 0 || prStatus.reviews.length > 0) && (
                          <button
                            type="button"
                            className="btn primary sm"
                            disabled={busy || (!Object.values(selectedChecks).some(Boolean) && !Object.values(selectedReviews).some(Boolean))}
                            onClick={() => void sendSelectedPrFeedback()}
                          >
                            Send selected to agent
                          </button>
                        )}
                        {prStatus.existing_pr.state === 'OPEN' && prStatus.forge !== 'gitlab' && (
                          confirmMerge ? (
                            <>
                              <span className="small" role="alert">
                                Merge {fl.requestLabel.toLowerCase()} #{prStatus.existing_pr.number} into {prStatus.existing_pr.base_branch || 'its base branch'}?
                              </span>
                              <button
                                type="button"
                                className="btn primary sm"
                                disabled={busy}
                                onClick={() => {
                                  setConfirmMerge(false);
                                  void runGit(
                                    { type: 'git_merge_pr', session_id: chat.id, pr_number: prStatus.existing_pr?.number },
                                    `${fl.requestLabel} merge requested.`,
                                  ).then((ok) => {
                                    if (ok) void openPrDialog();
                                  });
                                }}
                              >
                                Confirm merge
                              </button>
                              <button type="button" className="btn sm" disabled={busy} onClick={() => setConfirmMerge(false)}>
                                Cancel
                              </button>
                            </>
                          ) : (
                            <button type="button" className="btn sm" disabled={busy} onClick={() => setConfirmMerge(true)}>
                              Merge {fl.requestLabel.toLowerCase()}
                            </button>
                          )
                        )}
                      </div>
                    </>
                  ) : (
                    <form
                      style={{ display: 'flex', flexDirection: 'column', gap: 8 }}
                      onSubmit={(e) => {
                        e.preventDefault();
                        if (!prBase.trim() || prBase.trim() === prStatus.branch || !prTitle.trim()) return;
                        void runGit({ type: 'git_open_pr', session_id: chat.id, title: prTitle, body: prBody, base: prBase }, `${fl.requestLabel} opened.`)
                          .then((ok) => { if (ok) closePr(); });
                      }}
                    >
                      <label className="small">
                        Target branch
                        <input type="text" value={prBase} onChange={(e) => setPrBase(e.target.value)} style={{ width: '100%', marginTop: 4 }} />
                      </label>
                      <label className="small">
                        {fl.shortLabel} title
                        <input type="text" value={prTitle} onChange={(e) => setPrTitle(e.target.value)} placeholder="Short summary" style={{ width: '100%', marginTop: 4 }} />
                      </label>
                      <label className="small">
                        {fl.shortLabel} description
                        <textarea rows={3} value={prBody} onChange={(e) => setPrBody(e.target.value)} placeholder="Changes and verification" style={{ width: '100%', marginTop: 4 }} />
                      </label>
                      {prBase.trim() === prStatus.branch && <p className="error small" role="status">Choose a target branch different from the source branch.</p>}
                      <div className="row-actions">
                        <button type="button" className="btn sm" onClick={closePr}>Cancel</button>
                        <button type="submit" className="btn primary sm" disabled={busy || !prStatus.remote || !prTitle.trim() || !prBase.trim() || prBase.trim() === prStatus.branch}>
                          {busy ? 'Creating...' : `Create ${fl.requestLabel.toLowerCase()}`}
                        </button>
                      </div>
                    </form>
                  )}
                </>
              ) : (
                <p className="small">{busy ? 'Checking branch and forge status...' : 'Could not load pull request status.'}</p>
              )}
              {error && <p className="error small" role="alert">{error}</p>}
            </div>
          </div>
        </div>
          );
        })(), document.body
      )}
      {/* An action run from the toolbar itself (sync) has no menu to hold its error. */}
      {error && !menuOpen && !prOpen && (
        <p className="error small st-error" role="alert">
          <span className="grow">{error}</span>
          <button type="button" className="icon-btn" aria-label="Dismiss error" onClick={() => setError('')}><Icon name="close" size={12} /></button>
        </p>
      )}
    </div>
  );
}
