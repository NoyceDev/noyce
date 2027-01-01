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
  // Only the newest answer may land: a read from before Stop must not bring the line back.
  const latest = useRef(0);
  const ask = useCallback(async (type: 'desktop_status' | 'desktop_stop') => {
    const ticket = ++latest.current;
    const reply = await source.command({ type }, 'desktop_status');
    if (ticket === latest.current) setStatus(reply.status as DesktopStatus);
  }, [source]);
  // A computer without computer use (an older Noyce, the demo) answers an error: no line.
  const load = useCallback(() => { ask('desktop_status').catch(() => undefined); }, [ask]);
  useEffect(() => { setStatus(null); load(); }, [load]);
  useDataChanged(source, ['desktop'], load);

  if (!status?.active) return null;
  const stop = () => {
    setError('');
    ask('desktop_stop').catch((e: unknown) => setError(`Could not stop: ${reason(e, 'the computer did not answer')}.`));
  };
  return (
    <section className="desktop-strip" aria-label="Computer use">
      <span className="desktop-strip-who" role="status">{status.agent ? agentName(status.agent) : 'An agent'} is using {status.app || 'an app'}</span>
      {status.step && <span className="desktop-strip-step ellipsis" title={status.step}>{status.step}</span>}
      {status.locked && <span role="status">Your mouse and keyboard are held back.</span>}
      {error && <span className="error" role="alert">{error}</span>}
      <button type="button" className="btn outline sm" onClick={stop}>Stop</button>
    </section>
  );
}
