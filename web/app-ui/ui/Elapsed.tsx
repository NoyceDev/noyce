import { useEffect, useState } from 'react';
import { beganAt, formatElapsedSeconds, untilNextSecond } from './live-activity';

/**
 * How long something has been running, counted here second by second. It counts from `since` when the
 * start is known; otherwise from `seconds`, which the computer says every few seconds, or once.
 */
export function Elapsed({ seconds = null, since, live }: { seconds?: number | null; since?: string; live: boolean }) {
  const known = since ? Date.parse(since) : NaN;
  const [read, setRead] = useState(() => ({ seconds, start: beganAt(null, null, seconds ?? 0, Date.now()) }));
  useEffect(() => {
    if (seconds !== null) setRead((was) => was.seconds === seconds ? was : { seconds, start: beganAt(was.start, was.seconds, seconds, Date.now()) });
  }, [seconds]);
  const start = Number.isFinite(known) ? known : read.start;
  const counts = live && (Number.isFinite(known) || seconds !== null);
  const [, redraw] = useState(0);
  useEffect(() => {
    if (!counts) return;
    // Drawn again when the second changes: a fixed interval drifts, and then skips one or shows one twice.
    let timer = 0;
    const next = () => { timer = window.setTimeout(() => { redraw((n) => n + 1); next(); }, untilNextSecond(start, Date.now()) + 5); };
    next();
    return () => window.clearTimeout(timer);
  }, [counts, start]);
  return <>{formatElapsedSeconds(counts ? Math.max(0, (Date.now() - start) / 1000) : seconds)}</>;
}
