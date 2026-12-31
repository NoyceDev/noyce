import { useEffect, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { dotState } from '../data/activity';
import type { Chat, Source } from '../data/source';
import { Elapsed } from './Elapsed';
import { useFocusTrap } from './focus-trap';
import { Icon } from './Icon';
import { usePopoverFocus } from './popover-focus';
import {
  activeSubagentsForChat,
  activeTasksForChat,
  liveActivityPillLabel,
  type LiveTask,
} from './live-activity';
import { taskWord } from './running-words';

type RunningChatReply = {
  session_id?: string;
  tasks?: LiveTask[];
  can_background?: boolean;
};

/**
 * Compact live activity pill rendered above the composer only when subagents or
 * background tasks are active (or the current turn can be moved to the background).
 * Clicking the pill opens a clean modal listing active subagents and background tasks.
 */
export function LiveActivityPill({
  source,
  chat,
  onOpenChat,
  onOpenTask,
  onError,
}: {
  source: Source;
  chat: Chat;
  onOpenChat?: (id: string) => void;
  /** Opens what a background task prints. */
  onOpenTask?: (task: { id: string; label: string }) => void;
  onError?: (message: string) => void;
}) {
  const [tasks, setTasks] = useState<LiveTask[]>([]);
  const [replyCanBg, setReplyCanBg] = useState(false);
  const [open, setOpen] = useState(false);
  const [backgrounding, setBackgrounding] = useState(false);
  const [now, setNow] = useState(() => Date.now());

  useEffect(() => {
    let stopped = false;
    let timer: ReturnType<typeof setTimeout>;
    const load = async () => {
      try {
        const reply = await source.command({ type: 'running', session_id: chat.id }, 'running', 15000);
        if (stopped) return;
        const chats = Array.isArray(reply.chats) ? (reply.chats as RunningChatReply[]) : [];
        const match = chats.find((c) => c.session_id === chat.id) || chats[0];
        setTasks(activeTasksForChat(Array.isArray(match?.tasks) ? match.tasks : []));
        setReplyCanBg(Boolean(match?.can_background ?? (reply as { can_background?: boolean }).can_background));
        setNow(Date.now());
      } catch {
        if (stopped) return;
      }
      if (!stopped) {
        const interval = open || chat.state === 'running' ? 5000 : 10000;
        timer = setTimeout(load, interval);
      }
    };
    void load();
    return () => {
      stopped = true;
      clearTimeout(timer);
    };
  }, [source, chat.id, chat.state, chat.lastAt, open]);

  useEffect(() => {
    if (!open) return;
    setNow(Date.now());
    const id = window.setInterval(() => setNow(Date.now()), 1000);
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.stopPropagation();
        setOpen(false);
      }
    };
    window.addEventListener('keydown', onKey, true);
    return () => {
      window.clearInterval(id);
      window.removeEventListener('keydown', onKey, true);
    };
  }, [open]);

  // A modal: it takes focus, keeps Tab inside and gives focus back to the pill when it closes.
  const dialog = useRef<HTMLDivElement>(null);
  useFocusTrap(dialog, open);
  usePopoverFocus(open, () => dialog.current);

  const activeSubagents = activeSubagentsForChat(chat.subagents, now);
  const canBackground = Boolean(chat.canBackground || replyCanBg) && chat.state === 'running';
  const pillLabel = liveActivityPillLabel(activeSubagents.length, tasks.length);

  if (!pillLabel && !canBackground) return null;

  const hasWaiting = activeSubagents.some((s) => s.state === 'waiting');

  const handleBackground = async () => {
    if (backgrounding) return;
    setBackgrounding(true);
    try {
      if (source.desktop) {
        await source.desktop.post(`sessions/${encodeURIComponent(chat.id)}/background`, {});
      } else {
        await source.command({ type: 'background', session_id: chat.id }, 'background_ack');
      }
    } catch (err) {
      onError?.(err instanceof Error ? err.message : 'Could not move this task to the background.');
    } finally {
      setBackgrounding(false);
    }
  };

  return (
    <>
      <div className="live-activity-bar">
        {pillLabel && (
          <button
            type="button"
            className="live-activity-pill"
            onClick={() => setOpen(true)}
            aria-haspopup="dialog"
            aria-expanded={open}
          >
            <span className={`dot ${hasWaiting ? 'waiting' : 'running'}`} aria-hidden="true" />
            <span className="live-activity-pill-text">{pillLabel}</span>
          </button>
        )}
        {canBackground && (
          <button
            type="button"
            className="btn outline sm live-bg-btn"
            disabled={backgrounding}
            title="Move this running task to the background"
            onClick={() => void handleBackground()}
          >
            {backgrounding ? 'Backgrounding...' : 'Run in background'}
          </button>
        )}
      </div>
      {open && (activeSubagents.length > 0 || tasks.length > 0) && createPortal(
        <div className="modal-backdrop" onPointerDown={(e) => { if (e.target === e.currentTarget) setOpen(false); }}>
          <div ref={dialog} className="modal live-activity-modal" role="dialog" aria-modal="true" aria-labelledby="live-activity-title">
            <div className="live-activity-head">
              <h2 id="live-activity-title">Running activity</h2>
              <button type="button" className="btn ghost sm live-activity-close" aria-label="Close" onClick={() => setOpen(false)}>
                <Icon name="close" size={16} />
              </button>
            </div>
            <div className="live-activity-body">
              {activeSubagents.length > 0 && (
                <section className="live-activity-group" aria-label="Active subagents">
                  <h3>Subagents</h3>
                  <div className="live-activity-list">
                    {activeSubagents.map((sub) => {
                      const stateText = sub.state === 'running' ? 'working' : sub.state === 'waiting' ? 'waiting' : 'starting';
                      return (
                        <button
                          key={sub.id}
                          type="button"
                          className="live-activity-row"
                          onClick={() => { setOpen(false); onOpenChat?.(sub.id); }}
                        >
                          <span className={`dot ${dotState(sub, now)}`} aria-hidden="true" />
                          <span className="live-activity-name ellipsis">{sub.title}</span>
                          <span className="live-activity-meta">{stateText}</span>
                          {sub.startedAt && <span className="live-activity-time"><Elapsed since={sub.startedAt} live /></span>}
                          <Icon name="forward" size={14} />
                        </button>
                      );
                    })}
                  </div>
                </section>
              )}
              {tasks.length > 0 && (
                <section className="live-activity-group" aria-label="Background tasks">
                  <h3>Background tasks</h3>
                  <div className="live-activity-list">
                    {tasks.map((task) => {
                      const row = <>
                        <span className={`dot ${task.state === 'waiting' ? 'waiting' : 'running'}`} aria-hidden="true" />
                        <span className="live-activity-name ellipsis">{task.label}</span>
                        {task.state === 'waiting' && <span className="live-activity-time">{taskWord(task.state)}</span>}
                        {task.elapsed_seconds !== null && <span className="live-activity-time"><Elapsed seconds={task.elapsed_seconds} live /></span>}
                      </>;
                      return task.output && onOpenTask
                        ? <button key={task.id} type="button" className="live-activity-row" title="Show what it prints" onClick={() => { setOpen(false); onOpenTask(task); }}>{row}<Icon name="forward" size={14} /></button>
                        : <div key={task.id} className="live-activity-row static" title="This agent does not say where the output is">{row}</div>;
                    })}
                  </div>
                </section>
              )}
            </div>
          </div>
        </div>,
        document.body,
      )}
    </>
  );
}
