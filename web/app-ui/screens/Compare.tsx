// Compare: the same request given to two agents, each in its own worktree. Shows how each one is
// doing and what it changed, then keeps one result (merge) and discards the other.
import { useCallback, useEffect, useRef, useState } from 'react';
import { Icon } from '../ui/Icon';
import type { Change, Chat, Source } from '../data/source';
import { Confirm } from '../ui/Confirm';
import { reason } from '../ui/format';
import { LoadingState, SkRows } from '../ui/Skeleton';

type Side = { chat: Chat | undefined; reply: string; changes: Change[] };

const STATE_TEXT: Record<string, string> = { running: 'Working', waiting: 'Needs you', idle: 'Finished' };

/** How much of a reply and how many files show before the rest is behind a toggle. */
const REPLY_PREVIEW = 600;
const FILES_PREVIEW = 12;

export function Compare({ source, ids, chats, onOpenChat, onChanged, onDone }: { source: Source; ids: [string, string]; chats: Chat[] | null; onOpenChat: (id: string) => void; onChanged: () => void; onDone: () => void }) {
  const [sides, setSides] = useState<[Side, Side] | null>(null);
  const [loadError, setLoadError] = useState('');
  const [confirm, setConfirm] = useState<number | null>(null);
  const [note, setNote] = useState('');
  const [busy, setBusy] = useState(false);
  const [allFiles, setAllFiles] = useState([false, false]);

  // Each load is numbered; a reply from an older one never replaces a newer reading.
  const loadSeq = useRef(0);
  const load = useCallback(async () => {
    const seq = ++loadSeq.current;
    const read = async (id: string): Promise<Side> => {
      const [messages, changes] = await Promise.all([source.messages(id), source.changes(id)]);
      const reply = [...messages].reverse().find((m) => m.role === 'assistant' && !m.thought && m.text.trim())?.text || '';
      return { chat: chats?.find((c) => c.id === id || c.hostedId === id), reply, changes };
    };
    try {
      const next: [Side, Side] = [await read(ids[0]), await read(ids[1])];
      if (seq !== loadSeq.current) return;
      setSides(next);
      setLoadError('');
    } catch (e) {
      if (seq !== loadSeq.current) return;
      setLoadError(reason(e, 'the desktop did not answer'));
    }
  }, [source, ids, chats]);

  // The next refresh starts 4 s after the last one finished, and not while the window is hidden.
  useEffect(() => {
    let live = true;
    let timer: number | undefined;
    const tick = async () => {
      if (!document.hidden) await load();
      if (live) timer = window.setTimeout(() => void tick(), 4000);
    };
    void tick();
    return () => { live = false; window.clearTimeout(timer); loadSeq.current += 1; };
  }, [load]);

  const keep = async (index: number) => {
    if (busy) return;
    setBusy(true);
    setNote('');
    try {
      await source.command({ type: 'worktree_merge', session_id: ids[index] }, 'worktree_action_ack', 90000);
      const discarded = await source.command({ type: 'worktree_discard', session_id: ids[1 - index] }, 'worktree_action_ack', 90000)
        .then(() => true, (e: Error) => { setNote(`Kept the chosen version, but the other worktree could not be removed: ${reason(e, 'no answer')}. Open that chat to discard it.`); return false; });
      onChanged();
      if (discarded) onDone();
    } catch (e) {
      setNote((e as Error).message || 'That did not work. Open the chat to merge it by hand.');
    } finally {
      setBusy(false);
      setConfirm(null);
    }
  };

  return (
    <main className="panel page" aria-labelledby="compare-title">
      <div className="op-page">
        <header className="op-toolbar">
          <h1 id="compare-title">Compare</h1>
          <span className="op-toolbar-meta">Same prompt in two isolated worktrees · keep one, discard the other</span>
          <span className="op-toolbar-spacer" />
          <button type="button" className="btn sm outline icon-only" aria-label="Refresh" title="Refresh" onClick={() => void load()}><Icon name="refresh" size={14} /></button>
        </header>
        {note && <div className="op-attention-bar" role="alert"><span className="op-attention-msg">{note}</span></div>}
        {sides !== null && loadError && <div className="op-attention-bar" role="status"><span className="op-status warn"><span className="op-dot" aria-hidden="true" /></span><span className="op-attention-msg"><strong>Showing last result:</strong> {loadError}</span></div>}
        {sides === null ? (
          <LoadingState
            loading={!loadError}
            error={loadError}
            what="the comparison"
            onRetry={() => { setLoadError(''); void load(); }}
            skeleton={<div style={{ padding: '16px 20px' }}><SkRows n={4} icon={false} /></div>}
          />
        ) : (
        <div className="op-cmp-grid">
          {sides.map((side, i) => {
            const chat = side?.chat;
            const added = side?.changes.reduce((n, c) => n + c.added, 0) ?? 0;
            const removed = side?.changes.reduce((n, c) => n + c.removed, 0) ?? 0;
            const stateTone = chat?.state === 'running' ? 'lime' : chat?.state === 'waiting' ? 'warn' : 'ok';
            return (
              <section key={ids[i]} className="op-cmp-col" aria-label={chat?.agent || `Option ${i + 1}`}>
                <div style={{ padding: '14px 20px', borderBottom: '1px solid var(--line)', display: 'flex', justifyContent: 'space-between', alignItems: 'center', gap: 12 }}>
                  <div style={{ minWidth: 0 }}>
                    <h2 style={{ margin: 0, fontSize: 15 }}>{chat?.title || `Option ${i + 1}`}</h2>
                    <div className="op-row-sub">
                      <span className={`op-status ${stateTone}`}><span className="op-dot" aria-hidden="true" />{chat ? STATE_TEXT[chat.state] || chat.state : 'Starting...'}</span>
                      {chat?.agent && <span>{chat.agent}</span>}
                    </div>
                  </div>
                </div>
                <div className="op-spec op-cmp-spec">
                  <div className="op-spec-cell"><span className="op-spec-label">Changed files</span><span className="op-spec-val" style={{ fontSize: 15 }}>{side.changes.length}</span></div>
                  <div className="op-spec-cell"><span className="op-spec-label">Diff</span><span className="op-spec-val" style={{ fontSize: 15 }}><span style={{ color: 'var(--ok)' }}>+{added}</span><span style={{ color: 'var(--danger)' }}>−{removed}</span></span></div>
                </div>
                <div className="op-scroll" style={{ padding: '18px 20px', gap: 14 }}>
                  <span className="op-spec-label">Latest reply</span>
                  {side?.reply && side.reply.length > REPLY_PREVIEW ? (
                    <details className="compare-reply">
                      <summary>{side.reply.slice(0, REPLY_PREVIEW)}... <span className="faint small">Show the whole reply</span></summary>
                      <p>{side.reply}</p>
                    </details>
                  ) : <p className="compare-reply" style={{ margin: 0 }}>{side?.reply || 'Nothing yet.'}</p>}
                  <span className="op-spec-label" style={{ marginTop: 6 }}>Changes</span>
                  <ul className="tool-steps" style={{ margin: 0 }}>
                    {(side?.changes || []).slice(0, allFiles[i] ? undefined : FILES_PREVIEW).map((c) => <li key={c.file}><span className="op-mono ellipsis" title={c.file}>{c.file}</span><span className="op-num small"><span style={{ color: 'var(--ok)' }}>+{c.added}</span> <span style={{ color: 'var(--danger)' }}>−{c.removed}</span></span></li>)}
                    {side && side.changes.length === 0 && <li className="faint">No changes yet.</li>}
                  </ul>
                  {side && side.changes.length > FILES_PREVIEW && (
                    <button type="button" className="link-btn small" style={{ alignSelf: 'flex-start' }} onClick={() => setAllFiles((all) => all.map((v, j) => (j === i ? !v : v)))}>
                      {allFiles[i] ? 'Show fewer files' : `Show all ${side.changes.length} files`}
                    </button>
                  )}
                </div>
                <div style={{ padding: '12px 20px', borderTop: '1px solid var(--line)', display: 'flex', justifyContent: 'flex-end', gap: 8, background: 'color-mix(in srgb, var(--raised) 65%, var(--panel))' }}>
                  <button type="button" className="btn sm outline" onClick={() => onOpenChat(ids[i])}>Open chat</button>
                  <button type="button" className="btn sm primary" disabled={busy || !side || chat?.state === 'running' || Boolean(loadError)} title={chat?.state === 'running' ? 'Wait for this agent to finish before keeping its result.' : loadError ? 'Refresh the comparison before keeping a result.' : undefined} onClick={() => setConfirm(i)}>Keep this one</button>
                </div>
              </section>
            );
          })}
        </div>
        )}
      </div>
      {confirm !== null && (
        <Confirm title="Keep this result?" body="Its changes are merged into your project and the other copy is discarded. This cannot be undone." action="Keep and merge" busyAction="Merging..." onConfirm={() => keep(confirm)} onCancel={() => setConfirm(null)} />
      )}
    </main>
  );
}
