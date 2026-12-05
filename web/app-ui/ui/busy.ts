// One guard for buttons that do real work (delete, hibernate, merge, push, start...). While the
// request is in flight the action is busy: its button shows a short busy label and is disabled,
// and a second press, a repeated Enter or a shortcut does nothing. The guard is a ref, so even
// two presses that land before the next render run the work once.
import { useCallback, useEffect, useRef, useState } from 'react';

export type Busy = {
  /** Runs `work` unless an action with the same key is already running; resolves undefined then. */
  run: <T>(key: string, work: () => Promise<T>) => Promise<T | undefined>;
  /** True while `key` (or, with no key, any action) is running. */
  busy: (key?: string) => boolean;
};

/** Starts `work` unless `running` already holds `key`. Shared by the hook and plain callers. */
export async function runOnce<T>(running: Set<string>, key: string, work: () => Promise<T>, changed?: () => void): Promise<T | undefined> {
  if (running.has(key)) return undefined;
  running.add(key);
  changed?.();
  try {
    return await work();
  } finally {
    running.delete(key);
    changed?.();
  }
}

export function useBusy(): Busy {
  const running = useRef(new Set<string>());
  const mounted = useRef(true);
  const [, setTick] = useState(0);
  useEffect(() => { mounted.current = true; return () => { mounted.current = false; }; }, []);
  const changed = useCallback(() => { if (mounted.current) setTick((n) => n + 1); }, []);
  const run = useCallback(<T,>(key: string, work: () => Promise<T>) => runOnce(running.current, key, work, changed), [changed]);
  const busy = useCallback((key?: string) => (key ? running.current.has(key) : running.current.size > 0), []);
  return { run, busy };
}
