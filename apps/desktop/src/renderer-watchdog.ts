import { appendFileSync, mkdirSync, renameSync, statSync } from 'node:fs';
import * as path from 'node:path';

/** The few WebContents members the watchdog needs, so tests can drive it without Electron. */
export interface WatchedContents {
  on(event: 'unresponsive' | 'responsive', listener: () => void): unknown;
  on(event: 'render-process-gone', listener: (event: unknown, details: { reason: string; exitCode?: number }) => void): unknown;
  isDestroyed(): boolean;
  reload(): void;
}

export interface WatchdogOptions {
  log: (line: string) => void;
  /** How long the renderer may stay unresponsive before it is reloaded. */
  unresponsiveMs?: number;
  /** At most this many reloads inside `windowMs`; after that the watchdog only logs. */
  maxReloads?: number;
  windowMs?: number;
  /**
   * The window's visibility. While it is hidden or minimized the renderer is throttled and
   * looks frozen, so the reload waits until the window is shown and the page is still stuck.
   */
  visibility?: { isHidden: () => boolean; onShown: (listener: () => void) => void };
  now?: () => number;
  setTimer?: (fn: () => void, ms: number) => unknown;
  clearTimer?: (handle: unknown) => void;
}

export const UNRESPONSIVE_RELOAD_MS = 30_000;

/** Logs and recovers a renderer that froze or crashed; returns a function that stops any pending reload. */
export function watchRenderer(contents: WatchedContents, options: WatchdogOptions): () => void {
  const unresponsiveMs = options.unresponsiveMs ?? UNRESPONSIVE_RELOAD_MS;
  const maxReloads = options.maxReloads ?? 3;
  const windowMs = options.windowMs ?? 60_000;
  const now = options.now ?? Date.now;
  const setTimer = options.setTimer ?? ((fn, ms) => setTimeout(fn, ms));
  const clearTimer = options.clearTimer ?? ((handle) => clearTimeout(handle as ReturnType<typeof setTimeout>));
  let reloads: number[] = [];
  let pending: unknown = null;
  let stuck = false;

  const stop = () => { if (pending !== null) { clearTimer(pending); pending = null; } };
  const reload = (why: string) => {
    if (contents.isDestroyed()) return;
    const at = now();
    reloads = reloads.filter((time) => at - time < windowMs);
    if (reloads.length >= maxReloads) {
      options.log(`renderer: not reloading again (${reloads.length} reloads in the last ${Math.round(windowMs / 1000)}s); ${why}`);
      return;
    }
    reloads.push(at);
    options.log(`renderer: reloading (${why})`);
    try { contents.reload(); } catch (error) { options.log(`renderer: reload failed: ${error instanceof Error ? error.message : String(error)}`); }
  };

  contents.on('unresponsive', () => {
    options.log(`renderer: unresponsive, reloading in ${Math.round(unresponsiveMs / 1000)}s unless it recovers`);
    stop();
    stuck = true;
    pending = setTimer(() => {
      pending = null;
      if (options.visibility?.isHidden()) {
        options.log('renderer: still unresponsive but the window is hidden, will reload when it is shown');
        return;
      }
      stuck = false;
      reload('unresponsive');
    }, unresponsiveMs);
  });
  options.visibility?.onShown(() => {
    // Hidden at the deadline and never recovered: reload now that someone can see the window.
    if (stuck && pending === null && !contents.isDestroyed()) { stuck = false; reload('unresponsive, window shown'); }
  });
  contents.on('responsive', () => {
    stuck = false;
    if (pending !== null) options.log('renderer: responsive again');
    stop();
  });
  contents.on('render-process-gone', (_event, details) => {
    stop();
    stuck = false;
    options.log(`renderer: process gone (${details?.reason ?? 'unknown'}, exit code ${details?.exitCode ?? 'n/a'})`);
    // A clean exit is the window closing, not a failure.
    if (details?.reason === 'clean-exit') return;
    reload(`process gone: ${details?.reason ?? 'unknown'}`);
  });
  return stop;
}

/** Appends timestamped lines to `<dir>/desktop.log`, keeping one rotated copy at 1 MiB. Never throws. */
export function createFileLogger(dir: string, maxBytes = 1024 * 1024): (line: string) => void {
  const file = path.join(dir, 'desktop.log');
  return (line) => {
    try {
      mkdirSync(dir, { recursive: true });
      try { if (statSync(file).size > maxBytes) renameSync(file, file + '.1'); } catch { /* no log yet */ }
      appendFileSync(file, `${new Date().toISOString()} ${line}\n`);
    } catch { /* logging must never break the app */ }
  };
}
