import { useEffect, useState } from 'react';
import { formatElapsedSeconds } from './live-activity';

/**
 * How long something has been running. The computer says it every few seconds, or once; in between
 * it is counted on here, so the time does not stand still.
 */
export function Elapsed({ seconds, live }: { seconds: number | null; live: boolean }) {
  const begun = () => Date.now() - (seconds ?? 0) * 1000;
  const [start, setStart] = useState(begun);
  const [, redraw] = useState(0);
  // A new reading in whole seconds does not make the time jump back by one.
  useEffect(() => setStart((was) => Math.abs(was - begun()) < 2000 ? was : begun()), [seconds]);
  const counts = live && seconds !== null;
  useEffect(() => {
    if (!counts) return;
    const timer = window.setInterval(() => redraw((n) => n + 1), 1000);
    return () => window.clearInterval(timer);
  }, [counts]);
  return <>{formatElapsedSeconds(counts ? Math.max(0, (Date.now() - start) / 1000) : seconds)}</>;
}
