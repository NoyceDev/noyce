// Per-viewer interface preferences kept in this browser (or app). Not synced: they describe
// how this screen looks, not your data. Every read and write tolerates blocked storage.
import { useEffect, useState } from 'react';

const listeners = new Set<() => void>();

export function readPref<T>(key: string, fallback: T): T {
  try { const raw = localStorage.getItem(`gnomcode-${key}`); return raw == null ? fallback : (JSON.parse(raw) as T); } catch { return fallback; }
}

export function writePref<T>(key: string, value: T) {
  try { localStorage.setItem(`gnomcode-${key}`, JSON.stringify(value)); } catch { /* storage unavailable */ }
  listeners.forEach((fn) => fn());
}

/** A preference that updates everywhere it is used when any screen changes it. */
export function usePref<T>(key: string, fallback: T): [T, (v: T) => void] {
  const [value, setValue] = useState<T>(() => readPref(key, fallback));
  useEffect(() => {
    const sync = () => setValue(readPref(key, fallback));
    listeners.add(sync);
    return () => { listeners.delete(sync); };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key]);
  return [value, (v: T) => writePref(key, v)];
}
