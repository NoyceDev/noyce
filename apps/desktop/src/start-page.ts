import type { BrowserWindow } from 'electron';
import { windowChrome } from './security';

/**
 * What the window shows from the first moment until the console can be loaded: Noyce's mark, or
 * why the background service did not start. It has no script; its buttons are links to
 * `noyce-start:` addresses, which `connectBehindStartPage` catches.
 */
export function startPage(dark: boolean, failed = false): string {
  const [text, quiet, button] = dark ? ['#f5eee5', '#aba49b', '#c9f24b'] : ['#14180a', '#565b47', '#33450a'];
  const body = failed
    ? `<div role="alert"><h1>Noyce could not start</h1><p>Check that the local daemon is installed and try again.</p></div>
<nav><a class="main" href="noyce-start:retry">Try again</a><a href="noyce-start:quit">Quit</a></nav>`
    : '<p role="status">Starting Noyce</p>';
  return `data:text/html;charset=utf-8,${encodeURIComponent(`<!doctype html><html lang="en"><head><title>Noyce</title>
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'">
<style>
html{background:${windowChrome(process.platform, dark).backgroundColor};color:${text};font:14px/1.5 Inter,system-ui,sans-serif;color-scheme:${dark ? 'dark' : 'light'}}
header{position:fixed;inset:0 0 auto;height:52px;-webkit-app-region:drag}
body{margin:0;min-height:100vh;display:flex;flex-direction:column;align-items:center;justify-content:center;gap:16px;text-align:center;user-select:none}
svg{width:48px;height:48px}h1{margin:0;font-size:20px;font-weight:600}p{margin:0;color:${quiet}}h1+p{margin-top:8px}
nav{display:flex;gap:8px}a{padding:7px 14px;border:1px solid ${quiet};border-radius:8px;color:inherit;text-decoration:none;cursor:default}
a.main{border-color:${button};background:${button};color:${dark ? '#0a0d02' : '#ddf686'}}a:focus-visible{outline:2px solid ${text};outline-offset:2px}
</style></head><body><header></header>
<svg viewBox="0 0 256 256" aria-hidden="true"><path fill="${button}" d="M72 24H115.81L160.48 146.74A8 8 0 0 0 176 144V24H184A48 48 0 0 1 232 72V184A48 48 0 0 1 184 232H140.19L95.52 109.26A8 8 0 0 0 80 112V232H72A48 48 0 0 1 24 184V72A48 48 0 0 1 72 24Z"/></svg>
${body}</body></html>`)}`;
}

/** True for the start page itself and nothing else, for the window's request filter. */
export function isStartPage(url: string): boolean {
  return [true, false].some(dark => [true, false].some(failed => url === startPage(dark, failed)));
}

/**
 * Shows the start page while `connect` runs, and there too when it fails, until Try again makes it
 * work. Once Noyce quits or the window is closed the failure is passed on.
 */
export async function connectBehindStartPage(window: BrowserWindow, dark: boolean, connect: () => Promise<string>, quit: () => void): Promise<string> {
  // The console may be ready first and take the page's place, which ends this load.
  const show = (failed = false): Promise<void> => window.loadURL(startPage(dark, failed)).catch(() => {});
  let tryAgain = (): void => {};
  let quitting = false;
  window.webContents.on('will-navigate', (_event, target) => {
    if (target === 'noyce-start:retry') tryAgain();
    if (target === 'noyce-start:quit') { quitting = true; quit(); }
  });
  for (;;) {
    void show();
    try { return await connect(); } catch (error) {
      if (quitting || window.isDestroyed()) throw error;
      const asked = new Promise<void>(resolve => { tryAgain = resolve; });
      await show(true);
      await asked;
    }
  }
}
