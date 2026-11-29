// Keeps a screen current. Browsers slow timers right down for a window that is behind another
// app, so a screen that only polls shows old data when you come back. This refreshes the moment
// the window is visible or focused again, or the network returns.
import { useEffect, useRef } from 'react';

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
