// Keeps a screen current. Browsers slow timers right down for a window that is behind another
// app, so a screen that only polls shows old data when you come back. This refreshes the moment
// the window is visible or focused again, or the network returns.
import { useCallback, useEffect, useRef, useState } from 'react';
import type { Connection } from '../data/source';

export type NoticeAction = { label: string; run: () => void };
export type ShowNotice = (text: string, action?: NoticeAction) => void;

/** A message that goes away by itself, drawn by `Toast`. Repeated notices restart their lifetime;
    reduced motion changes only the visual transition. One with a button gives time to press it.
    Where problems come in too, `isProblem` tells them apart: those stay until dismissed. */
export function useTransientNotice(isProblem?: (text: string) => boolean): [string, ShowNotice, boolean, NoticeAction | undefined, boolean] {
  const [notice, setNotice] = useState<{ text: string; action?: NoticeAction } | null>(null);
  const [fading, setFading] = useState(false);
  const show = useCallback((text: string, action?: NoticeAction) => {
    setFading(false);
    setNotice(text ? { text, action } : null);
  }, []);
  const problem = Boolean(notice && isProblem?.(notice.text));
  useEffect(() => {
    if (!notice || problem) return;
    const stay = notice.action ? 15000 : 5000;
    const fade = window.setTimeout(() => setFading(true), stay - 500);
    const clear = window.setTimeout(() => setNotice(null), stay);
    return () => { window.clearTimeout(fade); window.clearTimeout(clear); };
  }, [notice, problem]);
  return [notice?.text ?? '', show, fading, notice?.action, problem];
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
