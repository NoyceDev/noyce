// The chat's note when an opted-in agent habit violation is detected after a turn.
// The desktop evaluates turns deterministically in Rust; this only displays and dismisses notes.
import { useCallback, useEffect, useState } from 'react';
import { touches, useDataChanged } from '../data/changes';
import type { Source } from '../data/source';

export type HabitNote = { id: string; turn_index: number; kind: string; message: string };

type HabitsConfig = {
  check_limits?: boolean;
  enforce_check_limits?: boolean;
  attach_proof?: boolean;
  enforce_attach_proof?: boolean;
  enforce_forbidden_commands?: boolean;
  forbidden_commands?: string[];
  enforce_protected_files?: boolean;
  protected_files?: string[];
};

function hasEnforcedHabit(h?: HabitsConfig): boolean {
  if (!h) return false;
  return Boolean(
    (h.check_limits && h.enforce_check_limits)
    || (h.attach_proof && h.enforce_attach_proof)
    || (h.enforce_forbidden_commands && h.forbidden_commands?.some((s) => s.trim()))
    || (h.enforce_protected_files && h.protected_files?.some((s) => s.trim())),
  );
}

export function HabitNotice({ source, chatId }: { source: Source; chatId: string }) {
  const [notes, setNotes] = useState<HabitNote[]>([]);
  const [busyId, setBusyId] = useState('');
  const [enforced, setEnforced] = useState(!source.desktop);

  const load = useCallback(() => source.command({ type: 'habit_notices', session_id: chatId }, 'habit_notices', 8000)
    .then((reply) => setNotes(Array.isArray(reply.notices) ? (reply.notices as HabitNote[]) : []))
    .catch(() => undefined), [source, chatId]);

  const refresh = useCallback(() => {
    if (!source.desktop) {
      setEnforced(true);
      void load();
      return;
    }
    void source.desktop
      .get<{ settings?: { defaults?: HabitsConfig; projects?: Record<string, HabitsConfig> } }>('settings/agent-habits')
      .then((res) => {
        const any = hasEnforcedHabit(res?.settings?.defaults)
          || Object.values(res?.settings?.projects || {}).some(hasEnforcedHabit);
        setEnforced(any);
        if (any) void load();
        else setNotes([]);
      })
      .catch(() => undefined);
  }, [source, load]);

  useEffect(() => {
    refresh();
  }, [refresh]);

  useDataChanged(source, ['messages', 'settings'], (change) => {
    if (touches(change, ['settings'])) {
      refresh();
      return;
    }
    if (!enforced) return;
    if (!change.chats?.length || change.chats.includes('*') || change.chats.includes(chatId)) {
      void load();
    }
  });

  if (!enforced || !notes.length) return null;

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
