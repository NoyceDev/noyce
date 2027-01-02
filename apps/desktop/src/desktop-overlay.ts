// What the person sees while an agent uses their computer: a green glow breathing in from the
// screen's edges while their mouse and keyboard are held back, an outline around the app in
// use, a drawn pointer that moves to each step, and a pill at the top that says who is doing
// what, with Stop. The daemon decides all of it (crates/daemon/src/desktop/status.rs); this file
// only draws.
import type { BrowserWindow, Display } from 'electron';
import { get, request as httpRequest } from 'node:http';

/** A rectangle in pixels. */
export interface Box { x: number; y: number; w: number; h: number }

/** The daemon's `Status` of computer use. */
export interface DesktopStatus {
  active: boolean;
  locked: boolean;
  chat: string;
  agent: string;
  app: string;
  window: Box | null;
  step: string;
  target: Box | null;
  op: string;
  pointer: boolean;
  seq: number;
}

const isBox = (it: unknown): it is Box => !!it && typeof it === 'object'
  && (['x', 'y', 'w', 'h'] as const).every(key => Number.isFinite((it as Record<string, unknown>)[key]));

/** One event of the daemon's stream, or null when it is not a status. */
export function parseStatus(data: string): DesktopStatus | null {
  let raw: Record<string, unknown>;
  try { raw = JSON.parse(data) as Record<string, unknown>; } catch { return null; }
  if (!raw || typeof raw !== 'object' || typeof raw.active !== 'boolean') return null;
  const text = (key: string): string => typeof raw[key] === 'string' ? raw[key] as string : '';
  return {
    active: raw.active,
    locked: raw.locked === true,
    chat: text('chat'),
    agent: text('agent'),
    app: text('app'),
    window: isBox(raw.window) ? raw.window : null,
    step: text('step'),
    target: isBox(raw.target) ? raw.target : null,
    op: text('op'),
    pointer: raw.pointer !== false,
    seq: typeof raw.seq === 'number' ? raw.seq : 0,
  };
}

/** Splits what arrived of a server-sent stream into whole events' data and the unfinished rest. */
export function takeEvents(buffer: string): { events: string[]; rest: string } {
  const parts = buffer.replace(/\r\n/g, '\n').split('\n\n');
  const rest = parts.pop() ?? '';
  const events = parts
    .map(part => part.split('\n').filter(line => line.startsWith('data:')).map(line => line.slice(5).trimStart()).join('\n'))
    .filter(Boolean);
  return { events, rest };
}

/**
 * The daemon measures the screen as the system does. Windows and X11 count real pixels, macOS
 * counts points, and Electron counts points everywhere: `scale` is real pixels per point on
 * the display in question.
 */
export function toPoints(box: Box, platform: NodeJS.Platform, scale: number): Box {
  if (platform === 'darwin' || !(scale > 0) || scale === 1) return box;
  return { x: Math.round(box.x / scale), y: Math.round(box.y / scale), w: Math.round(box.w / scale), h: Math.round(box.h / scale) };
}

/** The other way, for telling the daemon where Stop is. */
export function toPixels(box: Box, platform: NodeJS.Platform, scale: number): Box {
  if (platform === 'darwin' || !(scale > 0) || scale === 1) return box;
  return { x: Math.round(box.x * scale), y: Math.round(box.y * scale), w: Math.round(box.w * scale), h: Math.round(box.h * scale) };
}

/** What the pill says. Never what the agent types: the daemon's step text has none of it. */
export function pillText(status: Pick<DesktopStatus, 'agent' | 'app' | 'step' | 'locked'>): string {
  const who = status.agent || 'An agent';
  const where = status.app || 'an app';
  const doing = status.step ? `: ${status.step}` : '';
  return `${who} is using ${where}${doing}`.slice(0, 160);
}

/** Where the pill goes: top centre of the display's usable area. */
export function pillPlace(workArea: { x: number; y: number; width: number; height: number }): { x: number; y: number; width: number; height: number } {
  const width = Math.min(PILL_WIDTH, Math.max(240, workArea.width - 48));
  return { x: Math.round(workArea.x + (workArea.width - width) / 2), y: workArea.y + 14, width, height: PILL_HEIGHT };
}

const PILL_WIDTH = 560;
const PILL_HEIGHT = 48;
/** The address the pill's Stop goes to; the shell catches it, and nothing is loaded. */
export const STOP_ADDRESS = 'noyce-overlay:stop';

const page = (body: string, style: string, script: string): string => `data:text/html;charset=utf-8,${encodeURIComponent(`<!doctype html><html lang="en"><head><title>Noyce</title>
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'">
<style>html,body{margin:0;height:100%;overflow:hidden;background:transparent;user-select:none;cursor:default;font:13px/1.3 Inter,"Segoe UI",system-ui,sans-serif}${style}</style></head><body>${body}<script>${script}</script></body></html>`)}`;

/**
 * The full-screen layer: glow, outline and pointer. Clicks pass through all of it.
 *
 * The glow is two fixed layers whose opacity breathes, so only the compositor works while it
 * shows. With reduced motion it is still.
 */
export function glowPage(): string {
  return page(
    '<div id="glow" aria-hidden="true"><i></i><i></i><i></i></div><div id="frame" aria-hidden="true"></div>'
    + '<div id="ring" aria-hidden="true"></div><div id="caret" aria-hidden="true"></div>'
    + '<svg id="pointer" aria-hidden="true" viewBox="0 0 24 24"><path d="M5 3.2 19.2 11l-6.1 1.7-2.9 6.1z" fill="#f4fff0" stroke="#0b2a14" stroke-width="1.3" stroke-linejoin="round"/></svg>',
    `
#glow{position:fixed;inset:0;opacity:0;transition:opacity 320ms cubic-bezier(.2,.8,.2,1)}
#glow.on{opacity:1}
#glow i{position:absolute;inset:0}
#glow i:nth-child(1){box-shadow:inset 0 0 0 1px rgba(187,247,208,.55),inset 0 0 22px 2px rgba(74,222,128,.6)}
#glow i:nth-child(2){box-shadow:inset 0 0 90px 10px rgba(52,211,113,.42)}
#glow i:nth-child(3){box-shadow:inset 0 0 220px 36px rgba(22,163,74,.3);opacity:.35}
#frame{position:fixed;border-radius:10px;opacity:0;box-shadow:0 0 0 1.5px rgba(134,239,172,.85),0 0 0 3px rgba(21,128,61,.8),0 0 22px 2px rgba(74,222,128,.35);transition:opacity 240ms ease-out,left 180ms cubic-bezier(.2,.8,.2,1),top 180ms cubic-bezier(.2,.8,.2,1),width 180ms cubic-bezier(.2,.8,.2,1),height 180ms cubic-bezier(.2,.8,.2,1)}
#frame.on{opacity:.55}#frame.on.busy{opacity:1}
#pointer{position:fixed;left:0;top:0;width:26px;height:26px;margin:-3px 0 0 -5px;opacity:0;filter:drop-shadow(0 1px 2px rgba(0,0,0,.45)) drop-shadow(0 0 7px rgba(74,222,128,.75));transition:transform 150ms cubic-bezier(.2,.8,.2,1),opacity 200ms ease-out}
#pointer.on{opacity:1}
#ring{position:fixed;left:0;top:0;width:36px;height:36px;margin:-18px 0 0 -18px;border-radius:50%;border:2px solid rgba(134,239,172,.95);box-shadow:0 0 0 1.5px rgba(21,128,61,.85),inset 0 0 0 1.5px rgba(21,128,61,.85);opacity:0;pointer-events:none}
#ring.go{animation:ring 420ms cubic-bezier(.2,.8,.2,1)}
#caret{position:fixed;left:0;top:0;width:2px;height:20px;margin:-10px 0 0 12px;border-radius:1px;background:#86efac;box-shadow:0 0 0 1px rgba(21,128,61,.9),0 0 8px rgba(74,222,128,.9);opacity:0}
#caret.go{animation:caret 700ms steps(1,end) 2}
@keyframes ring{from{opacity:.95;scale:.35}to{opacity:0;scale:1.25}}
@keyframes caret{0%{opacity:1}50%{opacity:0}100%{opacity:1}}
@keyframes breathe{from{opacity:.3}to{opacity:1}}
@keyframes hold{from,to{opacity:.95}}
@keyframes swell{from{opacity:.55}to{opacity:1}}
@media(prefers-reduced-motion:no-preference){
#glow.on i:nth-child(2){animation:swell 1600ms cubic-bezier(.45,0,.55,1) infinite alternate}
#glow.on i:nth-child(3){animation:breathe 1600ms cubic-bezier(.45,0,.55,1) infinite alternate}}
@media(prefers-reduced-motion:reduce){#glow i:nth-child(3){opacity:.8}#pointer,#frame{transition:opacity 200ms}#ring.go{animation:hold 420ms steps(1,end)}#caret.go{animation:hold 700ms steps(1,end)}}`,
    `
const $=id=>document.getElementById(id);let last=-1;
function again(el){el.classList.remove('go');void el.offsetWidth;el.classList.add('go')}
function show(s){
$('glow').classList.toggle('on',!!s.locked);
const f=$('frame');f.classList.toggle('on',!!s.window);f.classList.toggle('busy',!!s.locked);
if(s.window){f.style.left=s.window.x+'px';f.style.top=s.window.y+'px';f.style.width=s.window.w+'px';f.style.height=s.window.h+'px'}
const p=$('pointer');
if(!s.pointer||!s.active){p.classList.remove('on');return}
if(!s.target)return;
const x=s.target.x+s.target.w/2,y=s.target.y+s.target.h/2,at='translate('+x+'px,'+y+'px)';
p.style.transform=at;p.classList.add('on');
if(s.seq===last)return;last=s.seq;
const typing=s.op==='type'||s.op==='set_text',mark=$(typing?'caret':'ring');
mark.style.transform=at;setTimeout(()=>again(mark),150);
}`,
  );
}

/** What the pill's page calls itself while the pointer is on the pill: the shell reads it to take clicks only there. */
export const OVER_PILL = 'Noyce over';

/**
 * The pill: who is using what, and Stop. `show` gives back where the pill is in its window, which
 * the daemon is told: while input is held, a click on the pill stops the run there.
 */
export function pillPage(): string {
  return page(
    `<main><span id="dot" aria-hidden="true"></span><p id="say" role="status"></p><a id="stop" href="${STOP_ADDRESS}" draggable="false" aria-keyshortcuts="Escape">Stop<kbd aria-hidden="true">Esc</kbd></a></main>`,
    `
body{display:flex;align-items:center;justify-content:center}
main{display:flex;align-items:center;gap:10px;max-width:calc(100% - 12px);box-sizing:border-box;height:36px;padding:0 5px 0 14px;border-radius:18px;background:rgba(14,18,14,.92);color:#eef5ea;border:1px solid rgba(134,239,172,.32);box-shadow:0 6px 18px rgba(0,0,0,.32);opacity:0;translate:0 -6px;transition:opacity 220ms ease-out,translate 220ms cubic-bezier(.2,.8,.2,1)}
main.on{opacity:1;translate:0 0}
#dot{flex:none;width:7px;height:7px;border-radius:50%;background:#6b7a6b;transition:background 200ms}
main.busy #dot{background:#4ade80;box-shadow:0 0 8px rgba(74,222,128,.9)}
p{margin:0;min-width:0;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
a{flex:none;display:flex;align-items:center;gap:7px;height:26px;padding:0 6px 0 12px;border-radius:13px;background:#eef5ea;color:#0e120e;font-weight:600;text-decoration:none;cursor:default;transition:background 120ms,scale 120ms ease-out}
a:hover{background:#fff}a:active{scale:.97}a:focus-visible{outline:2px solid #86efac;outline-offset:2px}
kbd{font:500 11px/1 Inter,"Segoe UI",system-ui,sans-serif;padding:3px 5px;border-radius:5px;background:rgba(14,18,14,.12);color:#2c382c}
main:not(.busy) kbd{display:none}main:not(.busy) a{padding-right:12px}
@media(prefers-reduced-motion:reduce){main{transition:opacity 200ms;translate:0 0}a{transition:none}}`,
    `
const m=document.querySelector('main');
m.addEventListener('mouseenter',()=>{document.title='${OVER_PILL}'});m.addEventListener('mouseleave',()=>{document.title='Noyce'});
function show(s){m.classList.toggle('on',!!s.active);m.classList.toggle('busy',!!s.locked);
if(s.active)document.getElementById('say').textContent=s.text;
const r=m.getBoundingClientRect();return[Math.floor(r.left),Math.floor(r.top),Math.ceil(r.width),Math.ceil(r.height)]}`,
  );
}

/**
 * Follows the daemon's status stream and calls `on` with each status. Comes back by itself when
 * the daemon goes away; while it is away `on` gets null, so nothing stays drawn over a dead run.
 * `url` is read again at every try. Returns what ends it.
 */
export function followDesktop(url: () => string, on: (status: DesktopStatus | null) => void, retryMs = 2000, quiet = 45_000): () => void {
  let ended = false;
  let live: ReturnType<typeof get> | null = null;
  let timer: ReturnType<typeof setTimeout> | null = null;
  // The daemon says something at least every 15 seconds; a stream quiet for this long is dead
  // (a daemon that was ended, or a port that takes the call and never answers).
  const quietMs = quiet;
  const later = (from?: ReturnType<typeof get>): void => {
    // A try that was already given up says nothing about the one that replaced it.
    if (ended || timer || (from && from !== live)) return;
    on(null);
    timer = setTimeout(() => { timer = null; connect(); }, retryMs);
  };
  const connect = (): void => {
    if (ended) return;
    let parsed: URL;
    try { parsed = new URL(url()); } catch { later(); return; }
    const request = get({ hostname: '127.0.0.1', port: parsed.port, path: '/api/v1/desktop/stream', headers: { Authorization: `Bearer ${parsed.searchParams.get('token')}`, Host: `127.0.0.1:${parsed.port}`, Accept: 'text/event-stream' } }, response => {
      if (response.statusCode !== 200) { response.resume(); later(request); return; }
      let buffer = '';
      response.setEncoding('utf8');
      response.on('data', (chunk: string) => {
        const taken = takeEvents(buffer + chunk);
        // A stream that never ends an event is not the daemon's.
        buffer = taken.rest.length > 64 * 1024 ? '' : taken.rest;
        for (const event of taken.events) {
          const status = parseStatus(event);
          if (status) on(status);
        }
      });
      for (const gone of ['end', 'error', 'close', 'aborted']) response.on(gone, () => later(request));
    });
    request.on('error', () => later(request));
    request.on('close', () => later(request));
    request.setTimeout(quietMs, () => request.destroy());
    live = request;
  };
  connect();
  return () => {
    ended = true;
    if (timer) clearTimeout(timer);
    live?.destroy();
  };
}

/** Sends one command to the daemon; resolves to whether it was taken. Never throws. */
export function tellDaemon(url: string, command: Record<string, unknown>): Promise<boolean> {
  return new Promise(resolve => {
    let parsed: URL;
    try { parsed = new URL(url); } catch { resolve(false); return; }
    const body = JSON.stringify(command);
    const request = httpRequest({ hostname: '127.0.0.1', port: parsed.port, path: '/api/v1/command', method: 'POST', timeout: 5000, headers: { Authorization: `Bearer ${parsed.searchParams.get('token')}`, Host: `127.0.0.1:${parsed.port}`, 'Content-Type': 'application/json', 'Content-Length': Buffer.byteLength(body) } }, response => {
      response.resume();
      response.on('end', () => resolve(response.statusCode === 200));
      response.on('error', () => resolve(false));
    });
    request.on('timeout', () => request.destroy());
    request.on('error', () => resolve(false));
    request.end(body);
  });
}

/**
 * A frameless, see-through window above everything that never takes the focus or shows in the
 * taskbar. `Window` is Electron's `BrowserWindow`, passed in so this file loads without Electron.
 */
export function openLayer(Window: typeof BrowserWindow, bounds: { x: number; y: number; width: number; height: number }, clickThrough: boolean): BrowserWindow {
  const layer = new Window({
    // Resizable, because Windows keeps a window that is not inside the area above the taskbar.
    ...bounds, show: false, frame: false, transparent: true, resizable: true, movable: false, minimizable: false, maximizable: false,
    fullscreenable: false, skipTaskbar: true, focusable: false, hasShadow: false, roundedCorners: false, title: 'Noyce',
    webPreferences: { contextIsolation: true, nodeIntegration: false, sandbox: true, devTools: false, partition: 'noyce-overlay' },
  });
  layer.setAlwaysOnTop(true, 'screen-saver');
  layer.setVisibleOnAllWorkspaces(true, { visibleOnFullScreen: true });
  if (clickThrough) layer.setIgnoreMouseEvents(true);
  layer.setBounds(bounds);
  layer.once('ready-to-show', () => { if (!layer.isDestroyed()) layer.showInactive(); });
  return layer;
}

/** The parts of Electron the overlay needs; the shell passes the real ones. */
export interface OverlayHost {
  platform: NodeJS.Platform;
  pid: number;
  /** Makes a frameless, see-through window that stays above everything and never takes focus. */
  open: (bounds: { x: number; y: number; width: number; height: number }, clickThrough: boolean) => BrowserWindow;
  /** The display a rectangle (in the daemon's pixels) is on. */
  displayAt: (box: Box | null) => Display;
  /** Exact conversions where the system has them (Windows, with displays of different scale). */
  points?: (box: Box) => Box;
  pixels?: (window: BrowserWindow, box: Box) => Box;
  /** The daemon's address now, or '' when there is none. */
  url: () => string;
  log: (line: string) => void;
}

/**
 * Draws the overlay from the daemon's statuses. `update(null)` (no daemon, or nobody has the
 * screen) takes everything away. Stop in the pill tells the daemon, which ends the run, gives
 * the person their mouse and keyboard back and takes the agent's timed permission away.
 */
export function desktopOverlay(host: OverlayHost): { update: (status: DesktopStatus | null) => void; close: () => void } {
  let glow: BrowserWindow | null = null;
  let pill: BrowserWindow | null = null;
  let shownOn = -1;
  let told = '';
  /** Shows the state in a layer; resolves to what its page gives back, or null. */
  const run = (window: BrowserWindow | null, state: unknown): Promise<unknown> => {
    if (!window || window.isDestroyed()) return Promise.resolve(null);
    return window.webContents.executeJavaScript(`show(${JSON.stringify(state)})`).catch(() => null);
  };
  const close = (): void => {
    for (const window of [glow, pill]) if (window && !window.isDestroyed()) window.destroy();
    glow = pill = null;
    shownOn = -1;
    if (told) { told = ''; void tellDaemon(host.url(), { type: 'desktop_overlay', stop_area: null, pid: host.pid }); }
  };
  const openOn = (display: Display): void => {
    close();
    shownOn = display.id;
    glow = host.open({ x: display.bounds.x, y: display.bounds.y, width: display.bounds.width, height: display.bounds.height }, true);
    pill = host.open(pillPlace(display.workArea), false);
    const stop = (event: { preventDefault: () => void }, address: string): void => {
      event.preventDefault();
      if (address !== STOP_ADDRESS) return;
      void tellDaemon(host.url(), { type: 'desktop_stop' }).then(taken => { if (!taken) host.log('could not tell the daemon to stop computer use'); });
    };
    pill.webContents.on('will-navigate', stop);
    // The window is wider than the pill in it: clicks beside the pill go to the app below.
    // Linux has no way to let them through and still notice the pointer, so there it takes all.
    if (host.platform !== 'linux') {
      const layer = pill;
      layer.setIgnoreMouseEvents(true, { forward: true });
      layer.webContents.on('page-title-updated', (_event, title) => {
        if (!layer.isDestroyed()) layer.setIgnoreMouseEvents(title !== OVER_PILL, { forward: true });
      });
    }
    pill.webContents.setWindowOpenHandler(() => ({ action: 'deny' }));
    void glow.loadURL(glowPage()).catch(() => {});
    void pill.loadURL(pillPage()).catch(() => {});
  };
  const update = (status: DesktopStatus | null): void => {
    if (!status?.active) { close(); return; }
    const display = host.displayAt(status.window);
    if (display.id !== shownOn) openOn(display);
    const scale = display.scaleFactor;
    const local = (box: Box | null): Box | null => {
      if (!box) return null;
      const points = host.points ? host.points(box) : toPoints(box, host.platform, scale);
      return { ...points, x: points.x - display.bounds.x, y: points.y - display.bounds.y };
    };
    const ready = (window: BrowserWindow | null, state: unknown): Promise<unknown> => new Promise(resolve => {
      if (!window || window.isDestroyed()) resolve(null);
      else if (window.webContents.isLoading()) window.webContents.once('did-finish-load', () => resolve(run(window, state)));
      else resolve(run(window, state));
    });
    void ready(glow, { active: true, locked: status.locked, window: local(status.window), target: local(status.target), op: status.op, pointer: status.pointer, seq: status.seq });
    const shown = pill;
    void ready(pill, { active: true, locked: status.locked, text: pillText(status) }).then(place => {
      if (!shown || shown !== pill || shown.isDestroyed()) return;
      // Where the pill is on the screen: a click there stops the run even while the person's
      // input is held back. A page that does not say takes its whole window.
      const at = shown.getBounds();
      const inside = Array.isArray(place) && place.length === 4 && place.every(n => Number.isFinite(n)) && place[2] > 0 && place[3] > 0
        ? (place as number[]) : [0, 0, at.width, at.height];
      const inPoints = { x: at.x + inside[0], y: at.y + inside[1], w: inside[2], h: inside[3] };
      const area = host.pixels ? host.pixels(shown, inPoints) : toPixels(inPoints, host.platform, scale);
      const key = `${host.url()} ${JSON.stringify(area)}`;
      if (key !== told) {
        told = key;
        void tellDaemon(host.url(), { type: 'desktop_overlay', stop_area: area, pid: host.pid }).then(taken => { if (!taken) told = ''; });
      }
    });
  };
  return { update, close };
}
