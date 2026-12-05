// A merge, rebase, cherry-pick or revert that stopped on conflicts: the files, Resolve with
// agent, Continue and Abort. Used by the Git pane and by a worktree merge into the project.
import { useState } from 'react';
import type { Source } from '../data/source';
import { commandReply } from '../data/source';
import { Confirm } from './Confirm';
import { conflictHeading, conflictPrompt, operationName, type ConflictExcerpt, type RepoState } from './git-actions';

export function GitConflicts({ source, chatId, state, onSendToAgent, onDone, onState }: {
  source: Source;
  chatId: string;
  state: RepoState;
  /** Sends a prompt to the chat's agent; resolves true when it was accepted. */
  onSendToAgent?: (prompt: string) => Promise<boolean>;
  /** Called with a plain result after Continue or Abort finished. */
  onDone: (message: string) => void;
  /** Called with the new state when Git stopped again (or null when it is over). */
  onState: (state: RepoState | null) => void;
}) {
  const [busy, setBusy] = useState('');
  const [error, setError] = useState('');
  const [sent, setSent] = useState(false);
  const [confirmAbort, setConfirmAbort] = useState(false);
  const op = operationName(state.operation);
  const target = state.target === 'base' ? { target: 'base' } : {};

  const run = async (kind: 'git_continue' | 'git_abort', label: string) => {
    setBusy(label);
    setError('');
    try {
      const reply = await source.command({ type: kind, session_id: chatId, ...target }, 'git_action_ack', 120000);
      setSent(false);
      onDone(typeof reply.message === 'string' ? reply.message : 'Done.');
      // Git may pause again (a rebase with more commits); ask where things stand now.
      const now = await source.command({ type: 'git_repo_state', session_id: chatId, ...target }, 'git_repo_state', 20000).catch(() => null);
      const next = now?.state as RepoState | undefined;
      onState(next?.operation ? { ...next, target: state.target } : null);
    } catch (cause) {
      const reply = commandReply(cause);
      setError(cause instanceof Error ? cause.message : 'The desktop did not answer. Try again.');
      const conflict = reply?.conflict as RepoState | undefined;
      if (conflict) onState({ ...conflict, target: state.target });
    } finally {
      setBusy('');
    }
  };

  const resolveWithAgent = async () => {
    if (!onSendToAgent) return;
    setBusy('Sending the conflicts to the agent...');
    setError('');
    try {
      let files: ConflictExcerpt[] = [];
      try {
        const reply = await source.command({ type: 'git_conflict_details', session_id: chatId, ...target }, 'git_conflict_details', 20000);
        files = Array.isArray(reply.files) ? (reply.files as ConflictExcerpt[]) : [];
      } catch {
        // The agent can still open the files itself; send the list without excerpts.
      }
      const ok = await onSendToAgent(conflictPrompt(state, files));
      if (ok) setSent(true);
      else setError('The agent did not take the message. Check the chat, then try again, or resolve the files yourself.');
    } finally {
      setBusy('');
    }
  };

  return (
    <section className="git-section git-conflict" aria-label="Conflicts">
      <div className="git-conflict-box" role="alert">
        <strong>{conflictHeading(state)}</strong>
        <p className="small">
          {state.conflicted.length > 0
            ? `These files need you to choose what to keep${state.target === 'base' ? ` in ${state.repo}` : ''}. Resolve them yourself or with the agent, then press Continue. Abort puts ${state.branch ?? 'the branch'} back as it was before the ${op}.`
            : `Press Continue to finish the ${op}, or Abort to put ${state.branch ?? 'the branch'} back as it was.`}
        </p>
        {state.conflicted.length > 0 && (
          <ul className="git-conflict-files">
            {state.conflicted.map((file) => <li key={file} className="mono small ellipsis" title={file}>{file}</li>)}
          </ul>
        )}
        <div className="row-actions">
          {onSendToAgent && state.conflicted.length > 0 && (
            <button type="button" className="btn primary sm" disabled={Boolean(busy)} onClick={() => void resolveWithAgent()}>Resolve with agent</button>
          )}
          <button type="button" className="btn sm outline" disabled={Boolean(busy)} onClick={() => void run('git_continue', `Continuing the ${op}...`)}>Continue</button>
          <button type="button" className="btn sm danger" disabled={Boolean(busy)} onClick={() => setConfirmAbort(true)}>Abort</button>
        </div>
        {!onSendToAgent && state.conflicted.length > 0 && <p className="small">This chat runs outside Noyce, so Noyce cannot send the conflicts to its agent. Resolve the files yourself, or ask the agent in its own window, then press Continue.</p>}
        {busy && <p className="small faint" role="status">{busy}</p>}
        {sent && !busy && <p className="small" role="status">Sent to the agent. When it says the files are resolved, press Continue.</p>}
        {error && <p className="error small" role="alert">{error}</p>}
      </div>
      {confirmAbort && (
        <Confirm
          title={`Abort the ${op}?`}
          body={`${state.branch ?? 'The branch'} goes back to where it was before the ${op}. Any conflict resolutions you made are thrown away.`}
          action={`Abort ${op}`}
          onCancel={() => setConfirmAbort(false)}
          onConfirm={() => { setConfirmAbort(false); void run('git_abort', `Aborting the ${op}...`); }}
        />
      )}
    </section>
  );
}
