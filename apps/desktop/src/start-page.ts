import type { BrowserWindow } from 'electron';
import { windowChrome } from './security';

/** What the start page says. */
export type Start =
  | { is: 'starting' }
  /** The chats are copied before an update, or updated. */
  | { is: 'updating' }
  /** `copy` is when the copy that Noyce can go back to was made. */
  | { is: 'failed'; why?: string; copy?: string };

const shown = new Set<string>();
const plain = (text: string): string => text.replace(/[&<>"]/g, it => `&#${it.charCodeAt(0)};`);

/**
 * What the window shows from the first moment until the console can be loaded: Noyce's mark, or
 * why the background service did not start. It has no script; its buttons are links to
 * `noyce-start:` addresses, which `connectBehindStartPage` catches.
 */
export function startPage(dark: boolean, now: Start = { is: 'starting' }): string {
  const [text, quiet, button] = dark ? ['#f5eee5', '#aba49b', '#c9f24b'] : ['#14180a', '#565b47', '#33450a'];
  const copy = now.is === 'failed' && now.copy ? `<a href="noyce-start:copy">Go back to the copy from ${plain(now.copy)}</a>` : '';
  const body = now.is === 'failed'
    ? `<div role="alert"><h1>Noyce could not start</h1><p>${plain(now.why || 'Check that the local daemon is installed and try again.')}</p>${copy && '<p>If you go back to the copy, what you have now is kept beside it.</p>'}</div>
<nav><a class="main" href="noyce-start:retry">Try again</a>${copy}<a href="noyce-start:quit">Quit</a></nav>`
    : now.is === 'updating'
      ? '<div role="status"><h1>Getting your chats ready</h1><p>Noyce keeps a copy of your chats before it changes how they are stored. With many chats this takes a few minutes.</p></div>'
      : '<p role="status">Starting Noyce</p>';
  const page = `data:text/html;charset=utf-8,${encodeURIComponent(`<!doctype html><html lang="en"><head><title>Noyce</title>
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'">
<style>
html{background:${windowChrome(process.platform, dark).backgroundColor};color:${text};font:14px/1.5 Inter,system-ui,sans-serif;color-scheme:${dark ? 'dark' : 'light'}}
header{position:fixed;inset:0 0 auto;height:52px;-webkit-app-region:drag}
body{margin:0;min-height:100vh;box-sizing:border-box;padding:60px 24px 24px;display:flex;flex-direction:column;align-items:center;justify-content:center;gap:16px;text-align:center;user-select:none}
svg{width:48px;height:48px;flex:none}h1{margin:0;font-size:20px;font-weight:600}p{margin:0;max-width:52ch;color:${quiet}}h1+p,p+p{margin-top:8px}
nav{display:flex;flex-wrap:wrap;justify-content:center;gap:8px}a{padding:7px 14px;border:1px solid ${quiet};border-radius:8px;color:inherit;text-decoration:none;cursor:default}
a.main{border-color:${button};background:${button};color:${dark ? '#0a0d02' : '#ddf686'}}a:focus-visible{outline:2px solid ${text};outline-offset:2px}
@media(prefers-reduced-motion:no-preference){
  body>div,body>p,nav{animation:start-in 260ms cubic-bezier(.2,.8,.2,1)}
  a{transition:scale 120ms ease-out}
  a:active{scale:.93}
}
@keyframes start-in{from{opacity:.3;translate:0 14px}}
</style></head><body><header></header>
<svg viewBox="0 0 256 256" aria-hidden="true"><path fill="${button}" d="M72 24H115.81L160.48 146.74A8 8 0 0 0 176 144V24H184A48 48 0 0 1 232 72V184A48 48 0 0 1 184 232H140.19L95.52 109.26A8 8 0 0 0 80 112V232H72A48 48 0 0 1 24 184V72A48 48 0 0 1 72 24Z"/></svg>
${body}</body></html>`)}`;
  shown.add(page);
  return page;
}

/** True for a start page this app made and nothing else, for the window's request filter. */
export function isStartPage(url: string): boolean {
  return shown.has(url);
}

/** Why the daemon did not start, when that has to do with the chats. */
export class ChatsNotReady extends Error {
  /** `copy` is the copy to go back to, if there is one. */
  constructor(why: string, readonly copy: { name: string; madeAt: string } | null) { super(why); }
}

const day = (iso: string): string => new Date(iso).toLocaleString([], { dateStyle: 'long', timeStyle: 'short' });

/**
 * Shows the start page while `connect` runs, and there too when it fails, until Try again makes it
 * work. Once Noyce quits or the window is closed the failure is passed on. `chats` says whether the
 * chats are being updated meanwhile, and goes back to a copy of them when the person chooses that.
 */
export async function connectBehindStartPage(window: BrowserWindow, dark: boolean, connect: () => Promise<string>, quit: () => void, chats?: { updating: () => boolean; goBack: (copy: string) => Promise<void> }): Promise<string> {
  // The console may be ready first and take the page's place, which ends this load.
  let shown: Promise<void> = Promise.resolve();
  const show = (now: Start): Promise<void> => (shown = window.loadURL(startPage(dark, now)).catch(() => {}));
  let answer: (goBack: boolean) => void = () => {};
  let quitting = false;
  window.webContents.on('will-navigate', (_event, target) => {
    if (target === 'noyce-start:retry') answer(false);
    if (target === 'noyce-start:copy') answer(true);
    if (target === 'noyce-start:quit') { quitting = true; quit(); }
  });
  /** Runs `work` behind the page, which says so once the chats are being updated. */
  const behind = async <T>(work: () => Promise<T>): Promise<T> => {
    void show({ is: 'starting' });
    const watch = setInterval(() => {
      if (!chats?.updating() || window.isDestroyed()) return;
      clearInterval(watch);
      void show({ is: 'updating' });
    }, 500);
    // The page is let finish loading before the console takes its place: Electron reports a load
    // that was cut off to the load that follows, and the console's own load then counts as failed.
    try { return await work(); } finally { clearInterval(watch); await shown; }
  };
  let copy: string | null = null;
  for (;;) {
    try {
      const goBackTo = copy;
      copy = null;
      if (goBackTo && chats) await behind(() => chats.goBack(goBackTo));
      return await behind(connect);
    } catch (error) {
      if (quitting || window.isDestroyed()) throw error;
      const offer = error instanceof ChatsNotReady ? error.copy : null;
      const asked = new Promise<boolean>(resolve => { answer = resolve; });
      await show({ is: 'failed', why: error instanceof ChatsNotReady ? error.message : undefined, copy: offer ? day(offer.madeAt) : undefined });
      if (await asked && offer) copy = offer.name;
    }
  }
}
