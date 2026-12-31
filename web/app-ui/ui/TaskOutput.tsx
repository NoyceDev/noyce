// What a background task prints, while it prints it. To read only: the agent runs the task, and what
// is typed into it from here could end or confuse it. Shown as a pane of a chat (`task:<chat>/<id>`) and in a
// window on the Running page.
import { type CSSProperties, type ReactNode, useEffect, useLayoutEffect, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import type { Source } from '../data/source';
import { NOTHING, nextOutput, type Output, type OutputReply, taskEnded } from '../data/task-output';
import { CopyButton } from './Copy';
import { Elapsed } from './Elapsed';
import { useFocusTrap } from './focus-trap';
import { Icon } from './Icon';
import { FileSelection } from './SendToAgent';
import { ToLatest } from './ToLatest';
import { takeWaitingSlot } from './waiting-slot';

const STATES: Record<string, string> = { running: 'Running', waiting: 'Waiting for your permission', completed: 'Finished', failed: 'Failed', stopped: 'Stopped' };

function useTaskOutput(source: Source, chatId: string, taskId: string, busy: () => boolean) {
  const [output, setOutput] = useState<Output>(NOTHING);
  const [task, setTask] = useState<OutputReply['task']>();
  const [notice, setNotice] = useState('');
  const [answered, setAnswered] = useState(false);
  const [held, setHeld] = useState(false);
  const reading = useRef(busy);
  reading.current = busy;

  useEffect(() => {
    let stopped = false;
    let timer = 0;
    let have = NOTHING;
    setOutput(NOTHING); setTask(undefined); setNotice(''); setAnswered(false); setHeld(false);
    // New text would take away what is being selected, so it waits until nothing is.
    const letSelect = async () => {
      while (!stopped && reading.current()) { setHeld(true); await new Promise((done) => { window.setTimeout(done, 250); }); }
      if (!stopped) setHeld(false);
    };
    // One question at a time: a slow link gets the newest lines, never a queue of old ones.
    const ask = async () => {
      // Nobody looks: the next answer brings the rest.
      if (document.hidden) { timer = window.setTimeout(() => void ask(), 500); return; }
      const free = takeWaitingSlot();
      let pause = free ? 0 : 800;
      try {
        const reply = await source.command({ type: 'task_output', session_id: chatId, task_id: taskId, after: have.after, seen: have.seen, wait: free !== null }, 'task_output', 15000) as unknown as OutputReply;
        free?.();
        await letSelect();
        if (stopped) return;
        const before = have.seen;
        have = nextOutput(have, reply);
        setOutput(have);
        setTask(reply.task);
        setNotice(reply.notice ?? '');
        if (reply.seen === undefined) pause = 3000;
        // The last lines can come right after the end is known, so it is asked once more.
        if (taskEnded(reply.task?.state)) { if (reply.seen === undefined || reply.seen === before) return; pause = 1000; }
      } catch (error) {
        if (stopped) return;
        setNotice(error instanceof Error && error.message ? error.message : 'The output could not be read.');
        pause = 5000;
      } finally {
        free?.();
        if (!stopped) setAnswered(true);
      }
      if (!stopped) timer = window.setTimeout(() => void ask(), pause);
    };
    void ask();
    return () => { stopped = true; window.clearTimeout(timer); };
  }, [source, chatId, taskId]);

  return { output, task, notice, answered, held };
}

const atEnd = (el: HTMLElement) => el.scrollHeight - el.scrollTop - el.clientHeight < 40;

/** The task's state and everything it printed, with the newest line in view. */
function TaskOutput({ source, chatId, taskId, label }: { source: Source; chatId: string; taskId: string; label: string }) {
  const scroller = useRef<HTMLDivElement>(null);
  const following = useRef(true);
  const putAt = useRef(0);
  const selecting = () => {
    const selection = window.getSelection();
    return Boolean(selection && !selection.isCollapsed && scroller.current?.contains(selection.anchorNode));
  };
  const { output, task, notice, answered, held } = useTaskOutput(source, chatId, taskId, selecting);
  const shown = output.text + output.line;
  useLayoutEffect(() => {
    const el = scroller.current;
    if (!el || !following.current) return;
    // The browser says that somebody scrolled a moment after they did: a line that comes in between
    // must not pull them back.
    following.current = el.scrollTop >= putAt.current - 1 || atEnd(el);
    if (following.current) { el.scrollTop = el.scrollHeight; putAt.current = el.scrollTop; }
  }, [shown]);
  const ended = taskEnded(task?.state);
  return (
    <>
      <div className="task-output-bar">
        <span className={`dot ${task?.state === 'running' ? 'running' : task?.state === 'waiting' ? 'waiting' : task?.state === 'failed' ? 'failed' : ''}`} aria-hidden="true" />
        <span className="grow faint small" role="status">{held ? 'Paused while text is selected' : task ? STATES[task.state] ?? 'No longer reported' : answered ? '' : 'Loading...'}</span>
        {task && task.elapsed_seconds !== null && <span className="faint small"><Elapsed seconds={task.elapsed_seconds} live={task.state === 'running'} /></span>}
        {shown && <CopyButton text={shown} label="Copy the output" />}
      </div>
      {notice && <p className="task-output-note notice" role="note"><Icon name="info" size={15} /><span className="grow">{notice}</span></p>}
      <div className="task-output-scroll" ref={scroller} tabIndex={0} role="region" aria-label={`Output of ${label}`}
        onScroll={(e) => { const el = e.currentTarget; following.current = atEnd(el); if (following.current) putAt.current = el.scrollTop; }}>
        <div>
          {output.cut && <p className="faint small">Earlier output is not shown.</p>}
          {shown ? <pre>{shown}</pre> : answered && !notice && <p className="faint">{ended ? 'This task printed nothing.' : 'Nothing printed yet.'}</p>}
        </div>
      </div>
      <ToLatest scroller={scroller} following={following} label="Go to the newest output" />
      <FileSelection root={scroller} path={`Output of ${label}`} language="text" />
    </>
  );
}

export function TaskOutputPane({ paneId, source, chatId, taskId, label, position, layoutControl, onClose }: {
  paneId: string; source: Source; chatId: string; taskId: string; label: string; position?: CSSProperties; layoutControl?: ReactNode; onClose: () => void;
}) {
  return (
    <section className="panel plugin-pane task-output workspace-tool-panel instance-pane" data-pane={paneId} style={position} aria-label={`Background task: ${label}`}>
      <header className="diff-head plugin-pane-head">
        {layoutControl}
        <span className="grow ellipsis" title={label}><b>{label}</b></span>
        <button type="button" className="icon-btn" aria-label={`Close ${label}`} title="Close pane" onClick={onClose}><Icon name="close" size={16} /></button>
      </header>
      <TaskOutput source={source} chatId={chatId} taskId={taskId} label={label} />
    </section>
  );
}

export function TaskOutputWindow({ source, chatId, taskId, label, onClose }: { source: Source; chatId: string; taskId: string; label: string; onClose: () => void }) {
  const box = useRef<HTMLDivElement>(null);
  const close = useRef(onClose);
  close.current = onClose;
  useFocusTrap(box);
  useEffect(() => {
    const before = document.activeElement as HTMLElement | null;
    box.current?.querySelector<HTMLElement>('button')?.focus();
    const onKey = (e: KeyboardEvent) => { if (e.key === 'Escape') { e.stopPropagation(); close.current(); } };
    window.addEventListener('keydown', onKey, true);
    return () => { window.removeEventListener('keydown', onKey, true); if (before?.isConnected) before.focus({ preventScroll: true }); };
  }, []);
  return createPortal(
    <div className="modal-backdrop" onPointerDown={(e) => { if (e.target === e.currentTarget) onClose(); }}>
      <div ref={box} className="modal task-output task-output-window" role="dialog" aria-modal="true" aria-label={`Background task: ${label}`}>
        <div className="live-activity-head">
          <h2 className="ellipsis" title={label}>{label}</h2>
          <button type="button" className="icon-btn" aria-label="Close" title="Close" onClick={onClose}><Icon name="close" size={16} /></button>
        </div>
        <TaskOutput source={source} chatId={chatId} taskId={taskId} label={label} />
      </div>
    </div>, document.body);
}
