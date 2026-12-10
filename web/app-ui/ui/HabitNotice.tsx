// The chat's note when an opted-in agent habit violation is detected after a turn.
// The desktop evaluates turns deterministically in Rust; this only displays and dismisses notes.
import { useCallback, useEffect, useState } from 'react';
import type { Source } from '../data/source';

export type HabitNote = { id: string; turn_index: number; kind: string; message: string };

export function HabitNotice({ source, chatId }: { source: Source; chatId: string }) {
  const [notes, setNotes] = useState<HabitNote[]>([]);
  const [busyId, setBusyId] = useState('');

  const load = useCallback(() => source.command({ type: 'habit_notices', session_id: chatId }, 'habit_notices', 8000)
    .then((reply) => setNotes(Array.isArray(reply.notices) ? (reply.notices as HabitNote[]) : []))
    .catch(() => undefined), [source, chatId]);

  useEffect(() => {
    void load();
    const timer = window.setInterval(() => { if (!document.hidden) void load(); }, 5000);
    return () => window.clearInterval(timer);
  }, [load]);

  if (!notes.length) return null;

  const dismiss = (id: string) => {
    setBusyId(id);
    source.command({ type: 'habit_notice_dismiss', session_id: chatId, id }, 'habit_notice_dismissed', 8000)
      .then((reply) => setNotes(Array.isArray(reply.notices) ? (reply.notices as HabitNote[]) : []))
      .catch(() => undefined)
      .finally(() => setBusyId(''));
  };

  return (
    <>
      {notes.map((n) => (
        <div key={n.id} className="notice" role="status">
          <span className="grow">{n.message}</span>
          <button type="button" className="btn" disabled={busyId === n.id} onClick={() => dismiss(n.id)}>
            {busyId === n.id ? 'Dismissing...' : 'Dismiss'}
          </button>
        </div>
      ))}
    </>
  );
}
