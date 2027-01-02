// One line under the title bar while an agent is using an app on the computer, with Stop. It
// shows on the computer and on a phone connected to it.
import { useCallback, useEffect, useRef, useState } from 'react';
import type { Source } from '../data/source';
import { useDataChanged } from '../data/changes';
import type { DesktopStatus } from './computer-use';
import { agentName, reason } from './format';

export function ComputerUseStrip({ source }: { source: Source }) {
  const [status, setStatus] = useState<DesktopStatus | null>(null);
  const [error, setError] = useState('');
  const [stopping, setStopping] = useState(false);
  // What a screen reader is told; its region stays on the page so the change is heard.
  const [said, setSaid] = useState('');
  // Only the newest answer may land: a read from before Stop must not bring the line back.
  const latest = useRef(0);
  const ask = useCallback(async (type: 'desktop_status' | 'desktop_stop') => {
    const ticket = ++latest.current;
    const reply = await source.command({ type }, 'desktop_status');
    if (ticket === latest.current) setStatus(reply.status as DesktopStatus);
  }, [source]);
  // A computer without computer use (an older Noyce, the demo) answers an error: no line.
  const load = useCallback(() => { ask('desktop_status').catch(() => undefined); }, [ask]);
  useEffect(() => { setStatus(null); setSaid(''); load(); }, [load]);
  useDataChanged(source, ['desktop'], load);

  const active = status?.active === true;
  const who = status?.agent ? agentName(status.agent) : 'An agent';
  const using = `${who} is using ${status?.app || 'an app'}`;
  useEffect(() => { setSaid((before) => (active ? using : before && 'Computer use ended')); }, [active, using]);
  useEffect(() => { if (!active) setError(''); }, [active]);

  const stop = () => {
    setError('');
    setStopping(true);
    ask('desktop_stop')
      .catch((e: unknown) => setError(`Could not stop: ${reason(e, 'the computer did not answer')}.`))
      .finally(() => setStopping(false));
  };
  return (
    <>
      <span className="sr-only" role="status">{said}</span>
      {status?.active && (
        <section className="desktop-strip" aria-label="Computer use">
          <span className="desktop-strip-who">{using}</span>
          {status.step && <span className="desktop-strip-step ellipsis" title={status.step}>{status.step}</span>}
          {status.locked && <span>{source.kind === 'account' ? "The computer's mouse and keyboard are paused." : 'Your mouse and keyboard are paused. Press Esc to take over.'}</span>}
          {error && <span className="error" role="alert">{error}</span>}
          <button type="button" className="btn outline sm" disabled={stopping} onClick={stop}>{stopping ? 'Stopping...' : 'Stop'}</button>
        </section>
      )}
    </>
  );
}
