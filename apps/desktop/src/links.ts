import type { WebContents } from 'electron';
import { isAllowedExternalUrl, isDaemonNavigation, isOpenableLink } from './security';

/**
 * Keeps the app window on the daemon's page. A link clicked in a chat opens in the system browser
 * (web addresses only); every other navigation away from the app page is blocked. A restarted daemon
 * can have another port, so the app passes a way to read it.
 */
export function handleLinks(contents: WebContents, daemonPort: number | (() => number), open: (url: string) => void): void {
  const onDaemon = (target: string): boolean => isDaemonNavigation(target, typeof daemonPort === 'number' ? daemonPort : daemonPort());
  contents.setWindowOpenHandler(details => {
    if (isAllowedExternalUrl(details.url) || isOpenableLink(details.url)) open(details.url);
    return { action: 'deny' };
  });
  // The window stays on the page it has: a reload or a hash change is fine, but a link to another
  // address on the daemon (a file name in a chat, say) would replace the app with a blank page.
  const samePage = (target: string): boolean => {
    try { return new URL(target).pathname === new URL(contents.getURL()).pathname; } catch { return false; }
  };
  contents.on('will-navigate', (event, target) => {
    if (onDaemon(target)) {
      if (!samePage(target)) event.preventDefault();
      return;
    }
    event.preventDefault();
    if (isOpenableLink(target)) open(target);
  });
  contents.on('will-redirect', (event, target) => { if (!onDaemon(target)) event.preventDefault(); });
}
