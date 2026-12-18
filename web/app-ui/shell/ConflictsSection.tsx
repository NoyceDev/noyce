// Predicted merge conflicts for this worktree: which files, who they collide with, and what to do.
import { MetaState } from '../ui/MetaState';
import { useCallback, useEffect, useState } from 'react';
import type { Change, Chat, Source } from '../data/source';
import { useDataChanged } from '../data/changes';
import { collisionName, describeKind, entriesOf, entryForChat, overlapsOf, badgeLabel, badgeTitle, type ConflictEntry } from '../ui/conflicts';
import { useRefreshOnReturn } from '../ui/live';
import { Icon } from '../ui/Icon';
import { conversationKey } from '../data/snapshot-chats';

export function ConflictsSection({ source, chat, changes, onOpenFile, onOpenChat, onToast }: {
  source: Source;
  chat: Chat;
  changes: Change[] | null;
  onOpenFile: (c: Change) => void;
  onOpenChat: (id: string) => void;
  onToast: (message: string) => void;
}) {
  const [entry, setEntry] = useState<ConflictEntry | null>(null);
  const [failed, setFailed] = useState('');
  const [open, setOpen] = useState(false);
  const [checking, setChecking] = useState(false);
  const [telling, setTelling] = useState('');
  // Shown inline too: on a phone the Overview sheet covers the toast.
  const [told, setTold] = useState<{ ok: boolean; text: string } | null>(null);

  const load = useCallback((refresh = false) => {
    if (refresh) setChecking(true);
    return source.command({ type: 'conflicts', ...(refresh ? { refresh: true } : {}) }, 'conflicts', refresh ? 60000 : 15000)
      .then((r) => { setFailed(''); setEntry(entryForChat(entriesOf(r), chat)); })
      .catch((e: Error) => setFailed(e.message || 'Noyce did not answer.'))
      .finally(() => setChecking(false));
  }, [source, chat.id, chat.hostedId]);
  const conversation = conversationKey(chat);
  useEffect(() => { setEntry(null); }, [conversation]);
  useEffect(() => { void load(); }, [load]);
  useEffect(() => {
    const timer = window.setInterval(() => void load(), 20000);
    return () => window.clearInterval(timer);
  }, [load]);
  useRefreshOnReturn(() => void load());
  // A worktree merged, discarded or committed anywhere updates the prediction at once.
  useDataChanged(source, ['worktrees', 'git'], () => void load(), 1500);

  const tell = (withId: string | null | undefined, key: string) => {
    setTelling(key);
    void source.command({ type: 'conflict_notify', session_id: entry?.session_id ?? chat.id, ...(withId ? { with_session_id: withId } : {}) }, 'conflict_notify_ack', 20000)
      .then((r) => {
        const text = r.status === 'queued' ? 'Queued for the agent. It will see it at its next safe pause.' : 'Sent to the agent.';
        setTold({ ok: true, text });
        onToast(text);
      })
      .catch((e: Error) => { setTold({ ok: false, text: e.message }); onToast(e.message); })
      .finally(() => setTelling(''));
  };

  if (!entry && !failed) return null;
  const conflicted = entry?.status === 'conflicts';
  const rows = entry ? overlapsOf(entry) : [];
  return (
    <div className="cf" data-state={failed ? 'error' : entry?.status}>
      <button type="button" className="ov-row" aria-expanded={open} onClick={() => setOpen((v) => !v)}
        title={failed ? `Could not check for conflicts: ${failed}` : entry?.error ? `${entry.error.what} ${entry.error.why}` : undefined}>
        <Icon name="branch" />
        <span className="grow">Merge conflicts</span>
        {entry && conflicted && <span className="cf-badge" title={badgeTitle(entry)}>{badgeLabel(entry)}</span>}
        {entry && entry.status === 'clean' && <MetaState text="No conflicts" empty />}
        {(failed || entry?.status === 'error') && <span className="meta">Not checked</span>}
        <Icon name={open ? 'chevronDown' : 'chevronRight'} size={14} />
      </button>
      {open && (
        <div className="cf-body">
          {failed && (
            <div className="cf-explain" role="alert">
              <strong>Could not check for conflicts.</strong>
              <span>{failed}</span>
              <span className="faint">Noyce reads git in the background and changes no files. Make sure the desktop app is running, then press Check again.</span>
            </div>
          )}
          {entry?.error && (
            <div className="cf-explain" role="alert">
              <strong>{entry.error.what}</strong>
              <span>{entry.error.why}</span>
              <span className="faint">{entry.error.recovery}</span>
            </div>
          )}
          {told && <p className={told.ok ? 'cf-note' : 'error'} role={told.ok ? 'status' : 'alert'} style={{ padding: '2px 10px' }}>{told.text}</p>}
          {entry?.status === 'clean' && <p className="ov-empty">{entry.branch} merges cleanly with {entry.base_branch} and the other worktrees.</p>}
          {entry?.uncommitted === 'not_included' && entry.uncommitted_note && <p className="cf-note" role="status">{entry.uncommitted_note}</p>}
          {entry?.uncommitted === 'included' && <p className="cf-note">Includes your uncommitted changes.</p>}
          {entry && rows.map((row) => {
            const change = (changes || []).find((c) => c.file === row.path);
            return (
              <div className="cf-file" key={row.path}>
                <div className="cf-file-head">
                  <span className="grow ellipsis cf-path" title={row.path}>{row.path}</span>
                  <button type="button" className="btn sm" disabled={!change} title={change ? undefined : 'This worktree has not changed this file. Open the other worktree to see its edit.'} onClick={() => change && onOpenFile(change)}>Open diff</button>
                </div>
                <div className="cf-kind faint">{describeKind(row.kind)}</div>
                <div className="cf-with">
                  {row.with.map((c) => (
                    c.session_id
                      ? <button key={c.branch} type="button" className="cf-chip" title={`Open the chat working on ${c.branch}`} onClick={() => onOpenChat(c.session_id!)}>{c.branch}</button>
                      : <span key={c.branch} className="cf-chip" data-base="true">{collisionName(c, entry)}</span>
                  ))}
                </div>
              </div>
            );
          })}
          {entry && entry.collisions.map((c) => (
            <div className="cf-hint" key={`${c.with}-${c.branch}`}>
              <div className="cf-hint-title"><Icon name="terminal" size={13} /><span className="ellipsis">{collisionName(c, entry)}</span></div>
              <p>{c.hint}</p>
              <div className="cf-actions">
                <button type="button" className="btn sm outline" disabled={Boolean(telling)} onClick={() => tell(c.session_id, c.branch)}>{telling === c.branch ? 'Sending...' : 'Tell the agent'}</button>
                {c.session_id && <button type="button" className="btn sm" onClick={() => onOpenChat(c.session_id!)}>Open other chat</button>}
              </div>
            </div>
          ))}
          <div className="cf-actions">
            <button type="button" className="btn sm" disabled={checking} onClick={() => void load(true)}>{checking ? 'Checking...' : 'Check again'}</button>
          </div>
        </div>
      )}
    </div>
  );
}
