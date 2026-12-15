// Compare: the same request given to two agents, each in its own worktree. Shows how each one is
// doing and what it changed, then keeps one result (merge) and discards the other.
import { useCallback, useEffect, useRef, useState } from 'react';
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
      <div className="page-inner">
        <div className="page-head"><h1 id="compare-title">Compare</h1></div>
        <p className="set-desc">Both agents got the same request and work in separate copies of your project, so neither touches your files until you keep one.</p>
        {note && <p className="error" role="alert">{note}</p>}
        {sides !== null && loadError && <p className="faint small" role="status">Could not refresh the comparison ({loadError}). Showing the last reading; it retries every few seconds.</p>}
        {sides === null ? (
          <LoadingState
            loading={!loadError}
            error={loadError}
            what="the comparison"
            onRetry={() => { setLoadError(''); void load(); }}
            skeleton={<SkRows n={4} icon={false} />}
          />
        ) : (
        <div className="compare-grid">
          {sides.map((side, i) => {
            const chat = side?.chat;
            const added = side?.changes.reduce((n, c) => n + c.added, 0) ?? 0;
            const removed = side?.changes.reduce((n, c) => n + c.removed, 0) ?? 0;
            return (
              <section key={ids[i]} className="compare-col" aria-label={chat?.agent || `Option ${i + 1}`}>
                <h2>{chat?.title || `Option ${i + 1}`}</h2>
                <div className="faint small">{chat ? `${chat.agent} - ${STATE_TEXT[chat.state] || chat.state}` : 'Starting...'}</div>
                <h3>Latest reply</h3>
                {side?.reply && side.reply.length > REPLY_PREVIEW ? (
                  <details className="compare-reply">
                    <summary>{side.reply.slice(0, REPLY_PREVIEW)}... <span className="faint small">Show the whole reply</span></summary>
                    <p>{side.reply}</p>
                  </details>
                ) : <p className="compare-reply">{side?.reply || 'Nothing yet.'}</p>}
                <h3>Changes {side ? <span className="faint small">{side.changes.length} files, +{added} -{removed}</span> : null}</h3>
                <ul className="tool-steps">
                  {(side?.changes || []).slice(0, allFiles[i] ? undefined : FILES_PREVIEW).map((c) => <li key={c.file}><span className="ellipsis" title={c.file}>{c.file}</span><span className="faint small">+{c.added} -{c.removed}</span></li>)}
                  {side && side.changes.length === 0 && <li className="faint">No changes yet.</li>}
                </ul>
                {side && side.changes.length > FILES_PREVIEW && (
                  <button type="button" className="link-btn small" onClick={() => setAllFiles((all) => all.map((v, j) => (j === i ? !v : v)))}>
                    {allFiles[i] ? 'Show fewer files' : `Show all ${side.changes.length} files`}
                  </button>
                )}
                <div className="compare-actions">
                  <button type="button" className="btn" onClick={() => onOpenChat(ids[i])}>Open chat</button>
                  <button type="button" className="btn primary" disabled={busy || !side || !chat || chat.state === 'running' || Boolean(loadError)} title={!chat ? 'This chat is still starting.' : chat.state === 'running' ? 'Wait for this agent to finish before keeping its result.' : loadError ? 'Refresh the comparison before keeping a result.' : undefined} onClick={() => setConfirm(i)}>Keep this one</button>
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
