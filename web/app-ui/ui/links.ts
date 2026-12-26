import { linkRoute } from './open-link.mjs';

/**
 * One place that opens web links. A chat registers a way to show its Browser pane; links then open
 * there on the desktop app, and everywhere else (a plain browser tab, Android, no chat open) they open
 * the way they always did, in a new tab or the system browser.
 *
 * Choices: a plain click opens the Noyce browser; Ctrl or Cmd plus click opens the system browser;
 * right-click offers both, plus Copy link address.
 */
type PaneOpener = (url: string) => void;
let host: PaneOpener | null = null;

/** The Browser pane only exists in the desktop app, so other places always use the system browser. */
const desktopHasBrowser = () => typeof window !== 'undefined' && Boolean((window as unknown as { noyceDesktop?: { browser?: unknown } }).noyceDesktop?.browser);

/** Registers how the current chat shows a page in its Browser pane. Returns the cleanup. */
export function registerLinkHost(open: PaneOpener): () => void {
  host = open;
  return () => { if (host === open) host = null; };
}

/** Whether a link can open in Noyce's browser right now. */
export function paneAvailable(pane?: PaneOpener): boolean { return Boolean(pane ?? host) && desktopHasBrowser(); }

/** Opens `url` in the system browser (the desktop app routes new windows there). */
export function openExternalLink(url: string): void {
  const route = linkRoute(url, { pane: false });
  if (route === 'ignore') return;
  window.open(url, '_blank', 'noopener,noreferrer');
}

/** Opens a link where it belongs. `pane` overrides the registered pane for one call. */
export function openLink(url: string, options: { external?: boolean; pane?: PaneOpener } = {}): void {
  const opener = options.pane ?? host;
  const route = linkRoute(url, { pane: paneAvailable(opener ?? undefined), external: options.external });
  if (route === 'pane' && opener) opener(url);
  else if (route === 'external') openExternalLink(url);
}

const LINK_MENU = 'noyce:link-menu';
type MenuAt = { url: string; x: number; y: number };

/** Opens the right-click menu for an address that is no element of the page, as in a terminal. */
export function showLinkMenu(url: string, x: number, y: number): void {
  window.dispatchEvent(new CustomEvent<MenuAt>(LINK_MENU, { detail: { url, x, y } }));
}

export function onLinkMenu(show: (at: MenuAt) => void): () => void {
  const heard = (event: Event) => show((event as CustomEvent<MenuAt>).detail);
  window.addEventListener(LINK_MENU, heard);
  return () => window.removeEventListener(LINK_MENU, heard);
}

/** The web address an element links to, or null for anything else. */
export function webLinkOf(target: EventTarget | null): { anchor: HTMLAnchorElement; url: string } | null {
  const anchor = (target as HTMLElement | null)?.closest?.('a[href]') as HTMLAnchorElement | null;
  if (!anchor || anchor.hasAttribute('download')) return null;
  const href = (anchor.getAttribute('href') || '').trim();
  return /^https?:\/\//i.test(href) ? { anchor, url: href } : null;
}

/**
 * Sends every web link click through openLink. Links that must leave the app carry `data-external`
 * and keep their normal behaviour (the desktop app opens target=_blank links in the system browser).
 */
export function installLinkClicks(): () => void {
  const onClick = (event: MouseEvent) => {
    if (event.defaultPrevented || event.button !== 0) return;
    const link = webLinkOf(event.target);
    if (!link || link.anchor.hasAttribute('data-external')) return;
    event.preventDefault();
    event.stopPropagation();
    // A link in a dialog (Settings, a sheet) goes to the system browser: a chat's Browser pane
    // would open it out of sight, behind the dialog.
    const inDialog = Boolean(link.anchor.closest('[aria-modal="true"], [role="dialog"]'));
    openLink(link.url, { external: event.ctrlKey || event.metaKey || inDialog });
  };
  document.addEventListener('click', onClick, true);
  return () => document.removeEventListener('click', onClick, true);
}
