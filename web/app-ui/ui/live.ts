// Keeps a screen current. Browsers slow timers right down for a window that is behind another
// app, so a screen that only polls shows old data when you come back. This refreshes the moment
// the window is visible or focused again, or the network returns.
import { useCallback, useEffect, useRef, useState } from 'react';
import type { Connection } from '../data/source';

/** Repeated notices restart their lifetime; reduced motion changes only the visual transition. */
export function useTransientNotice(): [string, (text: string) => void, boolean] {
  const [notice, setNotice] = useState<{ text: string } | null>(null);
  const [fading, setFading] = useState(false);
  const show = useCallback((text: string) => {
    setFading(false);
    setNotice(text ? { text } : null);
  }, []);
  useEffect(() => {
    if (!notice) return;
    const fade = window.setTimeout(() => setFading(true), 4500);
    const clear = window.setTimeout(() => setNotice(null), 5000);
    return () => { window.clearTimeout(fade); window.clearTimeout(clear); };
  }, [notice]);
  return [notice?.text ?? '', show, fading];
}

/** Remote reconnects keep the same Source instance; one-shot loads must observe link changes too. */
export function useConnectionRevision(connection?: Connection): number {
  const [revision, setRevision] = useState(0);
  useEffect(() => connection?.onChange(() => setRevision((value) => value + 1)), [connection]);
  return revision;
}

export function useRefreshOnReturn(refresh: () => void): void {
  const latest = useRef(refresh);
  latest.current = refresh;
  useEffect(() => {
    const back = () => { if (document.visibilityState === 'visible') latest.current(); };
    document.addEventListener('visibilitychange', back);
    window.addEventListener('focus', back);
    window.addEventListener('online', back);
    return () => {
      document.removeEventListener('visibilitychange', back);
      window.removeEventListener('focus', back);
      window.removeEventListener('online', back);
    };
  }, []);
}
