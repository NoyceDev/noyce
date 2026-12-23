// A task for several agents: a row for each step, with who does it, where, and how it stands. A tap
// opens its chat.
import { taskWords, type JakeStep, type JakeTask } from '../../data/jake';
import { AgentMark } from '../AgentMark';
import { Icon } from '../Icon';

const HOW: Record<JakeStep['how'], [word: string, icon: string | null]> = {
  next: ['Next', null], waits: ['Waiting', 'clock'], sending: ['On its way', null], working: ['Working', null], back: ['Bringing it back', null],
  done: ['Done', 'check'], changes: ['Wants changes', 'reply'], asks: ['Needs you', 'info'], stopped: ['Stopped', 'close'],
};

export function Steps({ task, onOpen }: { task: JakeTask; onOpen: (step: JakeStep) => void }) {
  return (
    <ol className="jake-steps" aria-label="Steps">
      {task.rows?.map((it) => {
        const [word, icon] = HOW[it.how];
        const how = it.how === 'waits' ? taskWords(task) : it.round > 1 && it.how !== 'next' ? `${word}, round ${it.round}` : word;
        const inside = <>
          <AgentMark agent={it.agent ?? ''} name={it.who} size={18} />
          <span className="jake-step-text">
            <span><strong>{it.who}</strong> <span className="jake-step-on">on {it.on}</span></span>
            <span className="jake-step-what">{it.what}</span>
            <span className="jake-step-how">{icon ? <Icon name={icon} size={13} /> : <i aria-hidden="true" />}{how}</span>
          </span>
        </>;
        return (
          <li key={it.place} data-how={it.how}>
            {it.chat ? <button type="button" title={`Open the chat of ${it.who}`} onClick={() => onOpen(it)}>{inside}<Icon name="chevronRight" size={14} /></button> : <div>{inside}</div>}
          </li>
        );
      })}
    </ol>
  );
}
