// The queue of heavy commands (builds, long tests) on this computer: who runs and who waits.
import { turnText, type Turn } from './workers';

export function HeavyCommands({ turns }: { turns: Turn[] }) {
  if (!turns.length) return null;
  return (
    <div className="wk-group" role="group" aria-labelledby="wk-turns">
      <h3 id="wk-turns" className="wk-group-title">Heavy commands</h3>
      <p className="wk-hint">Builds and long tests of workers take turns, so they do not slow each other down.</p>
      <ol className="wk-steps" aria-label="Heavy commands in order">
        {turns.map((turn) => (
          <li key={turn.id} data-state={turn.state}>
            <span className="wk-badge" data-tone={turn.state === 'running' ? 'ok' : 'neutral'}>{turn.state === 'running' ? 'Running' : 'Waiting'}</span>
            <span className="wk-turn">{turnText(turn)}</span>
          </li>
        ))}
      </ol>
    </div>
  );
}
