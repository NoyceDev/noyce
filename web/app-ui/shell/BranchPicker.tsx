import { useEffect, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import type { Source } from '../data/source';
import { Icon } from '../ui/Icon';
import { clickedDialogBackdrop } from '../ui/dismiss';
import { LoadingState, SkRows } from '../ui/Skeleton';

const choices = [
  { id: 'commit', label: 'Commit first', detail: 'Commit all changed and new files to the current branch, then switch.' },
  { id: 'stash', label: 'Stash and switch', detail: 'Save staged, unstaged, and new files to a Git stash, then switch. Restore the stash on your original branch when ready.' },
  { id: 'move', label: 'Move the work to a new worktree', detail: 'Move the changes to a new branch and folder based on the current branch. This session moves with them. The original branch stays checked out and Git keeps a stash backup.' },
] as const;

export function BranchPicker({ source, sessionId, branch, dirty, drafts, canMove, onSuccess, onClose }: {
  source: Source;
  sessionId: string;
  branch: string;
  dirty: boolean;
  drafts: string;
  canMove: boolean;
  onSuccess: (message: string) => void;
  onClose: () => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const search = useRef<HTMLInputElement>(null);
  const cancel = useRef<HTMLButtonElement>(null);
  const [branches, setBranches] = useState<string[] | null>(null);
  const [checkoutDirty, setCheckoutDirty] = useState<boolean | null>(null);
  const hasChanges = checkoutDirty ?? dirty;
  const [query, setQuery] = useState('');
  const [active, setActive] = useState(-1);
  const [target, setTarget] = useState('');
  const [choice, setChoice] = useState<(typeof choices)[number] | null>(null);
  const [message, setMessage] = useState('');
  const [committed, setCommitted] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [attempt, setAttempt] = useState(0);
  const name = query.trim();
  const matches = branches?.filter((item) => item.toLowerCase().includes(name.toLowerCase())) ?? [];
  const options = matches.filter((item) => item !== branch);
  const canCreate = Boolean(branches && name && !branches.includes(name));
  const optionCount = options.length + Number(canCreate);

  useEffect(() => {
    const element = dialog.current;
    element?.showModal();
    search.current?.focus();
    return () => element?.close();
  }, []);

  useEffect(() => {
    let ignore = false;
    void source.command({ type: 'git_branches', session_id: sessionId }, 'git_branches')
      .then((reply) => {
        if (!Array.isArray(reply.branches)) throw new Error('The branch list was missing from the reply.');
        if (!ignore) {
          setBranches(reply.branches.filter((item): item is string => typeof item === 'string'));
          setCheckoutDirty(typeof reply.dirty === 'boolean' ? reply.dirty : null);
        }
      })
      .catch((cause: Error) => {
        if (!ignore) setError(`Could not load branches. ${cause.message} Check that the workspace is available, then try again.`);
      });
    return () => { ignore = true; };
  }, [source, sessionId, attempt]);

  useEffect(() => {
    if (target) cancel.current?.focus();
    else search.current?.focus();
  }, [target, choice]);

  function close() {
    if (busy) return;
    dialog.current?.close();
    onClose();
  }

  async function run(req: Record<string, unknown>, action: string) {
    setBusy(true);
    setError('');
    let didCommit = committed;
    try {
      if (choice?.id === 'commit' && !committed) {
        await source.command({ type: 'git_commit', session_id: sessionId, message: message.trim() }, 'git_action_ack', 60000);
        didCommit = true;
        setCommitted(true);
      }
      const reply = await source.command({ ...req, session_id: sessionId }, 'git_action_ack', 60000);
      onSuccess(typeof reply.message === 'string' ? reply.message : 'Branch action completed.');
      dialog.current?.close();
      onClose();
    } catch (cause) {
      const reason = cause instanceof Error ? cause.message : 'The desktop returned no error details.';
      const failed = choice?.id === 'commit' && !didCommit ? 'commit changes' : action;
      setError(`${didCommit ? 'Changes were committed. ' : ''}Could not ${failed}. ${reason} Check Git status and address the reported issue before retrying.`);
    } finally {
      setBusy(false);
    }
  }

  function select(item: string, create: boolean) {
    if (drafts || busy) return;
    if (!create && hasChanges && !committed) {
      setError('');
      setTarget(item);
      return;
    }
    void run({ type: 'git_switch_branch', branch: item, create }, create ? 'create the branch' : 'switch branches');
  }

  function back() {
    setError('');
    if (choice) setChoice(null);
    else setTarget('');
  }

  return createPortal(
    <dialog
      ref={dialog} className="modal branch-picker" aria-labelledby="branch-picker-title"
      onCancel={(event) => { event.preventDefault(); close(); }}
      onClick={(event) => { if (clickedDialogBackdrop(event)) close(); }}
    >
      <div className="branch-picker-content">
        <header className="diff-head">
          <h2 id="branch-picker-title" className="grow">Branches</h2>
          <button type="button" className="icon-btn" aria-label="Close branches" disabled={busy} onClick={close}><Icon name="close" size={16} /></button>
        </header>
        <div className="branch-picker-body">
          <p className="small">Current branch <strong>{branch}</strong></p>
          {drafts && <p className="error small" role="status">Git cannot carry unsaved editor changes in {drafts}. Save or discard those edits before changing branches.</p>}
          {!target ? (
            <>
              <label htmlFor="st-branch-name">Find or create a branch</label>
              <input
                ref={search} id="st-branch-name" type="search" placeholder="Branch name" value={query}
                disabled={busy}
                onChange={(event) => { setQuery(event.target.value); setActive(-1); if (branches) setError(''); }}
                onKeyDown={(event) => {
                  if (event.key === 'Escape') { event.preventDefault(); close(); return; }
                  if (!optionCount || drafts || event.nativeEvent.isComposing) return;
                  if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
                    event.preventDefault();
                    const next = active < 0 ? (event.key === 'ArrowDown' ? 0 : optionCount - 1) :
                      (active + (event.key === 'ArrowDown' ? 1 : -1) + optionCount) % optionCount;
                    setActive(next);
                    dialog.current?.querySelector(`[data-branch-index="${next}"]`)?.scrollIntoView({ block: 'nearest' });
                  }
                  if (event.key === 'Enter') {
                    event.preventDefault();
                    const item = active < 0 && options.includes(name) ? name : options[Math.max(active, 0)];
                    select(item ?? name, item === undefined);
                  }
                }}
              />
              <LoadingState loading={!branches && !error} what="branches" compact skeleton={<SkRows n={3} icon={false} />} />
              {!branches && error && <button type="button" className="btn sm" onClick={() => { setError(''); setAttempt(attempt + 1); }}>Try again</button>}
              <div className="branch-options" role="group" aria-label="Branches">
                {matches.map((item) => {
                  const index = options.indexOf(item);
                  return <button key={item} type="button" className="menu-item" disabled={index < 0 || busy || Boolean(drafts)}
                    data-active={index >= 0 && active === index} data-branch-index={index} onClick={() => select(item, false)}>
                    <span className="grow">{item}</span>{index < 0 && <span className="sub">Current</span>}
                  </button>;
                })}
                {canCreate && <button type="button" className="menu-item" disabled={busy || Boolean(drafts)}
                  data-active={active === options.length} data-branch-index={options.length} onClick={() => select(name, true)}>
                  <span className="grow">Create branch “{name}”</span>
                </button>}
              </div>
              {canCreate && <p className="small faint">{hasChanges ? 'Your uncommitted changes will carry over to the new branch.' : 'The new branch starts from the current checkout.'}</p>}
            </>
          ) : (
            <>
              <p>{choice?.id === 'move' ? 'Move changes to a new worktree' : <>Switch to <strong>{target}</strong></>}</p>
              {choice ? (
                <form className="branch-picker-body branch-confirm" onSubmit={(event) => {
                  event.preventDefault();
                  if (busy || drafts || (choice.id === 'commit' && !committed && !message.trim())) return;
                  if (choice.id === 'move') void run({ type: 'worktree_move', move_changes: true }, 'move changes to a worktree');
                  else void run({ type: 'git_switch_branch', branch: target, create: false, stash: choice.id === 'stash' }, 'switch branches');
                }}>
                  <strong>{choice.label}</strong>
                  <p className="small">{choice.detail}</p>
                  {choice.id === 'commit' && !committed && (
                    <label className="branch-picker-body branch-confirm">Commit message
                      <input type="text" value={message} disabled={busy} onChange={(event) => setMessage(event.target.value)} />
                    </label>
                  )}
                  <div className="row-actions">
                    <button type="button" className="btn sm" ref={cancel} disabled={busy} onClick={back}>Cancel</button>
                    <button type="submit" className="btn primary sm" disabled={busy || Boolean(drafts) || (choice.id === 'commit' && !committed && !message.trim())}>
                      {busy ? 'Working…' : choice.id === 'commit' ? (committed ? 'Try switching again' : 'Commit and switch') : choice.id === 'move' ? 'Move changes' : choice.label}
                    </button>
                  </div>
                </form>
              ) : (
                <>
                  <p className="small">{committed ? 'Your changes were committed. You can retry the switch.' : 'You have uncommitted changes. Choose what to do with them.'}</p>
                  {committed ? <button type="button" className="btn primary sm" disabled={busy || Boolean(drafts)} onClick={() => void run({ type: 'git_switch_branch', branch: target }, 'switch branches')}>Try switching again</button> :
                    choices.filter((item) => canMove || item.id !== 'move').map((item) => (
                      <button type="button" className="btn branch-choice" key={item.id} disabled={Boolean(drafts)} onClick={() => setChoice(item)}>
                        <strong>{item.label}</strong><span className="small">{item.detail}</span>
                      </button>
                    ))}
                  <button type="button" className="btn sm" ref={cancel} disabled={busy} onClick={back}>Back to branches</button>
                </>
              )}
            </>
          )}
          {busy && !choice && <p className="small" role="status">Updating checkout…</p>}
          {error && <p className="error small" role="alert">{error}</p>}
        </div>
      </div>
    </dialog>, document.body,
  );
}
