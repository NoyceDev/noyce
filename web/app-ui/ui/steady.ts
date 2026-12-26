// What a memoised part of the page needs to be left alone: callbacks that stay the same, and words
// about time that change by themselves instead of with every draw around them.
import { useCallback, useRef, useSyncExternalStore } from 'react';

/** A callback that stays the same between draws and always runs the newest `fn`. */
export function useSteady<A extends unknown[], R>(fn: (...args: A) => R): (...args: A) => R {
  const latest = useRef(fn);
  latest.current = fn;
  return useCallback((...args: A) => latest.current(...args), []);
}

const TICK_MS = 15_000;
const listeners = new Set<() => void>();
let timer = 0;
const tick = () => { for (const fn of [...listeners]) fn(); };

/** One timer for every label. A window that comes back was slowed down: its labels are read again at once. */
function onTick(fn: () => void): () => void {
  if (!listeners.size) {
    timer = window.setInterval(tick, TICK_MS);
    document.addEventListener('visibilitychange', tick);
  }
  listeners.add(fn);
  return () => {
    listeners.delete(fn);
    if (listeners.size) return;
    window.clearInterval(timer);
    document.removeEventListener('visibilitychange', tick);
  };
}

/** Words that depend on the time, like "5m" or a chat's dot: draws again only when they change. */
export function useTicking<T extends string>(read: () => T): T {
  return useSyncExternalStore(onTick, read, read);
}
