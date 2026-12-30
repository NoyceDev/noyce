// The Git pane's line view of one changed file: stage, unstage or discard a hunk, or pick
// single lines. The desktop rebuilds every patch from git's own diff and refuses a selection
// made on a diff that has since changed.
import { useCallback, useEffect, useRef, useState } from 'react';
import { Icon } from './Icon';
import type { Source } from '../data/source';
import { commandReply } from '../data/source';
import { Confirm } from './Confirm';
import { FileSelection } from './SendToAgent';
import {
  changedLines, discardLinesText, lineKey, lineLabel, lineSign, picksFromSelection, plural, toggleHunkLines, toggleLine,
  type DiffSide, type FileDiff, type FileDiffs, type LineSelection,
} from './git-actions';

type PendingDiscard = { side: DiffSide; hunks: { index: number; lines?: number[] }[]; lines: number; wholeHunk: boolean };

export function GitHunks({ source, chatId, path, disabled, onChanged, onToast }: {
  source: Source;
  chatId: string;
  path: string;
  disabled?: boolean;
  /** Called after any change so the pane reloads its file list. */
  onChanged: () => void;
  onToast: (message: string) => void;
}) {
  const [diffs, setDiffs] = useState<FileDiffs | null>(null);
  const [loading, setLoading] = useState(true);
  const [working, setWorking] = useState('');
  const [error, setError] = useState('');
  const [selected, setSelected] = useState<Record<DiffSide, LineSelection>>({ staged: new Set(), unstaged: new Set() });
  const [discard, setDiscard] = useState<PendingDiscard | null>(null);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      const reply = await source.command({ type: 'git_file_diff', session_id: chatId, path }, 'git_file_diff', 30000);
      setDiffs(reply.diff as FileDiffs);
      setSelected({ staged: new Set(), unstaged: new Set() });
    } catch (cause) {
      setError(`Could not load the lines of ${path}. ${cause instanceof Error ? cause.message : 'The desktop did not answer.'} Press Retry.`);
    } finally {
      setLoading(false);
    }
  }, [source, chatId, path]);

  useEffect(() => { setError(''); void load(); }, [load]);

  const apply = async (side: DiffSide, target: 'stage' | 'unstage' | 'discard', hunks: { index: number; lines?: number[] }[], label: string) => {
    const diff = side === 'staged' ? diffs?.staged : diffs?.unstaged;
    if (!diff || working) return;
    setWorking(label);
    setError('');
    try {
      const reply = await source.command({ type: 'git_apply_selection', session_id: chatId, path, target, revision: diff.revision, hunks }, 'git_action_ack', 60000);
      onToast(typeof reply.message === 'string' ? reply.message : 'Done.');
      onChanged();
      await load();
    } catch (cause) {
      const reply = commandReply(cause);
      setError(cause instanceof Error ? cause.message : 'The desktop did not answer. Try again.');
      // The diff moved on: show the current one so the next choice is made on what is there.
      if (reply?.code === 'stale' || reply?.code === 'apply_failed') await load();
    } finally {
      setWorking('');
    }
  };

  const root = useRef<HTMLDivElement>(null);
  const busy = Boolean(working) || Boolean(disabled);

  const section = (side: DiffSide, diff: FileDiff) => {
    const selection = selected[side];
    const count = selection.size;
    const picks = picksFromSelection(selection);
    const title = side === 'staged' ? 'Staged' : diffs?.untracked ? 'New file, not staged' : 'Not staged';
    return (
      <div className="git-hunk-section" key={side}>
        <div className="git-hunk-section-head"><span className="ov-label">{title}</span></div>
        {diff.whole_file_only ? (
          <p className="small faint">{diff.whole_file_only} Use {side === 'staged' ? 'Unstage' : 'Stage'} on the file row.</p>
        ) : diff.hunks.map((hunk, hi) => {
          const lines = changedLines(hunk);
          const allPicked = lines > 0 && hunk.lines.every((l, li) => l.kind === 'ctx' || selection.has(lineKey(hi, li)));
          return (
            <div className="git-hunk" key={`${side}-${hi}`}>
              <div className="git-hunk-head">
                <input
                  type="checkbox"
                  className="control-check"
                  aria-label={`Select every changed line in hunk ${hi + 1}`}
                  checked={allPicked}
                  disabled={busy}
                  onChange={() => setSelected((s) => ({ ...s, [side]: toggleHunkLines(s[side], diff.hunks, hi) }))}
                />
                <span className="mono faint ellipsis grow" title={hunk.header}>{hunk.header}</span>
                {side === 'unstaged' ? (
                  <>
                    <button type="button" className="btn sm" disabled={busy} onClick={() => void apply(side, 'stage', [{ index: hi }], 'Staging hunk...')}>Stage hunk</button>
                    <button type="button" className="icon-btn danger" aria-label={`Discard hunk ${hi + 1}`} title="Discard hunk" disabled={busy} onClick={() => setDiscard({ side, hunks: [{ index: hi }], lines, wholeHunk: true })}><Icon name="trash" size={15} /></button>
                  </>
                ) : (
                  <button type="button" className="btn sm" disabled={busy} onClick={() => void apply(side, 'unstage', [{ index: hi }], 'Unstaging hunk...')}>Unstage hunk</button>
                )}
              </div>
              <div className="git-hunk-lines">
                {hunk.lines.map((line, li) => line.kind === 'ctx' ? (
                  <div key={li} className="git-hunk-line ctx" data-line={`new:${line.new ?? 0}`}>
                    <span className="git-hunk-pick" aria-hidden="true" />
                    <code>{` ${line.text}`}</code>
                  </div>
                ) : (
                  <label key={li} className={`git-hunk-line ${line.kind}`} data-line={line.kind === 'del' ? `old:${line.old ?? 0}` : `new:${line.new ?? 0}`}>
                    <input
                      type="checkbox"
                      className="control-check"
                      aria-label={lineLabel(line)}
                      checked={selection.has(lineKey(hi, li))}
                      disabled={busy}
                      onChange={() => setSelected((s) => ({ ...s, [side]: toggleLine(s[side], hi, li) }))}
                    />
                    <code>{`${lineSign(line.kind)}${line.text}`}{line.no_newline && <span className="faint"> (no newline at end)</span>}</code>
                  </label>
                ))}
              </div>
            </div>
          );
        })}
        {count > 0 && (
          <div className="git-hunk-bar" role="group" aria-label={`Selected ${side === 'staged' ? 'staged' : 'unstaged'} lines`}>
            <span className="small grow">{plural(count, 'line')} selected</span>
            {side === 'unstaged' ? (
              <>
                <button type="button" className="btn primary sm" disabled={busy} onClick={() => void apply(side, 'stage', picks, 'Staging lines...')}>Stage lines</button>
                <button type="button" className="icon-btn danger" aria-label="Discard lines" title="Discard lines" disabled={busy} onClick={() => setDiscard({ side, hunks: picks, lines: count, wholeHunk: false })}><Icon name="trash" size={15} /></button>
              </>
            ) : (
              <button type="button" className="btn primary sm" disabled={busy} onClick={() => void apply(side, 'unstage', picks, 'Unstaging lines...')}>Unstage lines</button>
            )}
            <button type="button" className="icon-btn" aria-label="Clear selection" title="Clear selection" disabled={busy} onClick={() => setSelected((s) => ({ ...s, [side]: new Set() }))}><Icon name="close" size={15} /></button>
          </div>
        )}
      </div>
    );
  };

  const confirmText = discard ? discardLinesText(path, discard.lines, discard.wholeHunk) : null;

  return (
    <div ref={root} className="git-hunks" role="region" aria-label={`Lines of ${path}`} aria-busy={loading || Boolean(working) || undefined}>
      {error && (
        <div className="error small git-hunks-error" role="alert">
          <span className="grow">{error}</span>
          <button type="button" className="btn sm outline" disabled={loading} onClick={() => { setError(''); void load(); }}>Retry</button>
        </div>
      )}
      {working && <p className="small faint" role="status">{working}</p>}
      {loading && !diffs && <p className="small faint" role="status">Loading lines...</p>}
      {diffs && !diffs.staged && !diffs.unstaged && !loading && <p className="small faint">No line changes in this file now. Refresh the Git pane.</p>}
      {diffs?.unstaged && section('unstaged', diffs.unstaged)}
      {diffs?.staged && section('staged', diffs.staged)}
      <FileSelection root={root} path={path} />
      {discard && confirmText && (
        <Confirm
          title={confirmText.title}
          body={confirmText.body}
          action={confirmText.action}
          onCancel={() => setDiscard(null)}
          onConfirm={() => {
            const { side, hunks, wholeHunk } = discard;
            setDiscard(null);
            void apply(side, 'discard', hunks, wholeHunk ? 'Discarding hunk...' : 'Discarding lines...');
          }}
        />
      )}
    </div>
  );
}
