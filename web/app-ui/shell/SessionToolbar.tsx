import { useEffect, useRef, useState } from 'react';
import type { Change, Chat, GitBranch, Source } from '../data/source';
import { Icon } from '../ui/Icon';
import { collectSessionSources } from './sources';

type GitActionPanel = 'commit' | 'switch' | 'move' | 'env' | null;

export function SessionToolbar({
  source,
  chat,
  messages,
  changes,
  gitBranch,
  worktreeBranch,
  onOpenDiff,
  onOpenSources,
  onOpenTerminal,
  onRefresh,
  onToast,
}: {
  source: Source;
  chat: Chat;
  messages: { role: string; text: string }[] | null;
  changes: Change[];
  gitBranch: GitBranch | null;
  worktreeBranch: string | null;
  onOpenDiff: (c: Change) => void;
  onOpenSources: () => void;
  onOpenTerminal: () => void;
  onRefresh: () => void;
  onToast: (m: string) => void;
}) {
  const [menuOpen, setMenuOpen] = useState(false);
  const [panel, setPanel] = useState<GitActionPanel>(null);
  const [commitMsg, setCommitMsg] = useState('');
  const [branchInput, setBranchInput] = useState('');
  const [createBranch, setCreateBranch] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const wrapRef = useRef<HTMLDivElement>(null);

  // Close open menus and reset transient inputs on session/context switch.
  useEffect(() => {
    setMenuOpen(false);
    setPanel(null);
    setError('');
    setCommitMsg('');
    setBranchInput('');
  }, [chat.id]);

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
  const hasOrigin = Boolean(gitBranch?.upstream) || Boolean(worktreeBranch);
  const isDirty = changes.length > 0;
  const isDetached = branch === 'HEAD (detached)' || branch === '';
  const added = changes.reduce((sum, c) => sum + c.added, 0);
  const removed = changes.reduce((sum, c) => sum + c.removed, 0);
  const sourcesCount = collectSessionSources(messages || []).length;
  const repoLabel = chat.project || (chat.workspace ? chat.workspace.split(/[\\/]/).filter(Boolean).pop() : 'Workspace');

  const runGit = async (req: Record<string, unknown>, fallbackMsg: string) => {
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
      setBranchInput('');
      onRefresh();
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : 'Git action failed.');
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
          <span className="st-branch ellipsis" title={gitBranch?.upstream ? `Tracks ${gitBranch.upstream}` : branch}>
            <Icon name="branch" size={13} />
            <span className="ellipsis">{branch}</span>
          </span>
        ) : (
          <span className="st-branch faint">No branch</span>
        )}
        {changes.length > 0 && (
          <button
            type="button"
            className="btn sm st-diff-btn"
            aria-label={`View ${changes.length} changed files (+${added} -${removed})`}
            onClick={() => onOpenDiff(changes[0])}
          >
            <span className="add">+{added}</span>
            <span className="del">-{removed}</span>
          </button>
        )}
        <button type="button" className="btn sm" onClick={onOpenSources}>
          <Icon name="attach" size={13} />
          Sources{sourcesCount > 0 ? ` (${sourcesCount})` : ''}
        </button>
      </div>

      <div className="st-right">
        <button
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

        {menuOpen && (
          <div className="menu st-menu" role="menu" aria-label="Session Git actions">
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
              disabled={isDirty || busy}
              title={isDirty ? 'Commit or stash uncommitted changes before switching branches' : undefined}
              onClick={() => { setPanel(panel === 'switch' ? null : 'switch'); setError(''); }}
            >
              <span className="grow">Switch branch...</span>
              {isDirty && <span className="sub">Dirty</span>}
            </button>

            <button
              type="button"
              role="menuitem"
              className="menu-item"
              disabled={isDetached || !hasOrigin || busy}
              title={!hasOrigin ? 'No origin remote configured' : undefined}
              onClick={() => void runGit({ type: 'git_open_pr', session_id: chat.id }, 'Pull request opened.')}
            >
              <span className="grow">Create pull request</span>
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

            {panel === 'switch' && (
              <form
                className="st-subpanel"
                onSubmit={(e) => {
                  e.preventDefault();
                  void runGit({ type: 'git_switch_branch', session_id: chat.id, branch: branchInput, create: createBranch }, 'Switched branch.');
                }}
              >
                <label htmlFor="st-branch-name" className="sr">Branch name</label>
                <input
                  id="st-branch-name"
                  type="text"
                  autoFocus
                  placeholder="Branch name"
                  value={branchInput}
                  onChange={(e) => setBranchInput(e.target.value)}
                />
                <label className="small">
                  <input type="checkbox" checked={createBranch} onChange={(e) => setCreateBranch(e.target.checked)} /> Create new branch
                </label>
                <div className="row-actions">
                  <button type="button" className="btn sm" onClick={() => setPanel(null)}>Cancel</button>
                  <button type="submit" className="btn primary sm" disabled={!branchInput.trim() || busy}>
                    {busy ? 'Switching...' : 'Switch'}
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
    </div>
  );
}
