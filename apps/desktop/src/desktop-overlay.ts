// What the person sees while an agent uses their computer: a green glow breathing in from the
// screen's edges while their mouse and keyboard are held back, an outline around the app in
// use, a drawn pointer that moves to each step, and a pill at the top that says who is doing
// what, with Stop. When the agent has to ask first, the question shows as a card under the pill,
// also before the agent has the screen: Noyce is rarely in front then. The daemon decides all of
// it (crates/daemon/src/desktop/status.rs); this file only draws, and sends the answer back.
import type { BrowserWindow, Display } from 'electron';
import { get, request as httpRequest } from 'node:http';

/** A rectangle in pixels. */
export interface Box { x: number; y: number; w: number; h: number }

/** One choice of a question. */
export interface AskOption { label: string; description: string }
/** One question of a waiting card. The text names windows of other apps: never trust it. */
export interface AskQuestion { id: string; header: string; text: string; options: AskOption[] }
/** The permission card that waits for the person; the same card is in the chat and on the phone. */
export interface DesktopAsk { id: string; agent: string; questions: AskQuestion[] }
/** One question's answer, as the daemon takes it. */
export interface AskAnswer { question_id: string; values: string[] }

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
  /** Set also while `active` is false: the first question for an app comes before the screen. */
  ask: DesktopAsk | null;
}

const isBox = (it: unknown): it is Box => !!it && typeof it === 'object'
  && (['x', 'y', 'w', 'h'] as const).every(key => Number.isFinite((it as Record<string, unknown>)[key]));

/**
 * The waiting card of a status, or null when there is none or it is not one we can show whole.
 * Ids and labels go back to the daemon as they came, so one that is too long makes the card
 * unusable here; what is only shown is cut. A card with more questions or options than fit is
 * not shown in part: it stays in the chat.
 */
export function parseAsk(raw: unknown): DesktopAsk | null {
  if (!raw || typeof raw !== 'object') return null;
  const card = raw as Record<string, unknown>;
  const name = (value: unknown, most: number): string | null => typeof value === 'string' && value.length > 0 && value.length <= most ? value : null;
  const shown = (value: unknown, most: number): string => typeof value === 'string' ? value.slice(0, most) : '';
  const id = name(card.id, 200);
  if (!id || !Array.isArray(card.questions) || card.questions.length < 1 || card.questions.length > 4) return null;
  const questions: AskQuestion[] = [];
  for (const one of card.questions as unknown[]) {
    if (!one || typeof one !== 'object') return null;
    const question = one as Record<string, unknown>;
    const questionId = name(question.id, 200);
    const text = shown(question.text, 500);
    if (!questionId || !text || questions.some(it => it.id === questionId)) return null;
    if (!Array.isArray(question.options) || question.options.length < 1 || question.options.length > 6) return null;
    const options: AskOption[] = [];
    for (const choice of question.options as unknown[]) {
      if (!choice || typeof choice !== 'object') return null;
      const option = choice as Record<string, unknown>;
      const label = name(option.label, 80);
      if (!label) return null;
      options.push({ label, description: shown(option.description, 200) });
    }
    questions.push({ id: questionId, header: shown(question.header, 80), text, options });
  }
  return { id, agent: shown(card.agent, 80), questions };
}

/**
 * What to send for a card: one picked option per question, in the card's order, or null while a
 * question has none. `picked` is the chosen label by question id.
 */
export function askAnswers(ask: DesktopAsk, picked: Record<string, string>): AskAnswer[] | null {
  const answers: AskAnswer[] = [];
  for (const question of ask.questions) {
    const label = Object.hasOwn(picked, question.id) ? picked[question.id] : undefined;
    if (label === undefined || !question.options.some(option => option.label === label)) return null;
    answers.push({ question_id: question.id, values: [label] });
  }
  return answers;
}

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
    ask: parseAsk(raw.ask),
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

/** Where the question card goes: top centre, just under the pill's place, as tall as the card. */
export function askPlace(workArea: { x: number; y: number; width: number; height: number }, height: number): { x: number; y: number; width: number; height: number } {
  const width = Math.min(ASK_WIDTH, Math.max(240, workArea.width - 48));
  const y = workArea.y + 14 + PILL_HEIGHT + 6;
  const most = Math.max(40, workArea.y + workArea.height - y - 14);
  return { x: Math.round(workArea.x + (workArea.width - width) / 2), y, width, height: Math.max(40, Math.min(Math.ceil(height), most)) };
}

const PILL_WIDTH = 560;
const PILL_HEIGHT = 48;
const ASK_WIDTH = 440;
/** The address a choice in the question card goes to, with `?q=<question>&o=<option>` as numbers; the shell catches it. */
export const PICK_ADDRESS = 'noyce-overlay:pick';
/** Said in the card when the answer did not reach the daemon. */
export const ASK_FAILED = 'Could not send that. Answer in Noyce.';
/** Said in a card with several questions until each has a choice. */
export const ASK_HINT = 'Answer each question to send.';
/**
 * How long a question card takes no click after it comes up, in milliseconds. It comes up while
 * the person works in another app: a click that was already on its way must not answer it.
 */
export const ASK_GUARD_MS = 700;

/**
 * How long a card still takes no click, in milliseconds; 0 when a click counts. `shownAt` is when
 * the card came up on the same clock as `now`, or null while it is not up yet.
 */
export function askWait(shownAt: number | null, now: number): number {
  if (shownAt === null) return ASK_GUARD_MS;
  const since = now - shownAt;
  if (since >= ASK_GUARD_MS) return 0;
  // A clock that went back, or no clock: wait the whole time.
  return since >= 0 ? ASK_GUARD_MS - since : ASK_GUARD_MS;
}
/** The address the pill's Stop goes to; the shell catches it, and nothing is loaded. */
export const STOP_ADDRESS = 'noyce-overlay:stop';
/**
 * The key that stops computer use from anywhere while an agent has the screen, also between two
 * lists of steps, when the daemon is not listening for Esc. Not Esc alone: that stays with the
 * app in front.
 */
export const STOP_KEY = 'Control+Alt+Escape';

/** How the stop key is written for the person. */
export function stopKeyLabel(platform: NodeJS.Platform): string {
  return platform === 'darwin' ? 'Control+Option+Esc' : 'Ctrl+Alt+Esc';
}

/**
 * What to do with the stop key now. It is asked for once when an agent gets the screen and given
 * back when nobody has it; `asked` is whether it was asked for since the screen was last free.
 */
export function stopKeyStep(active: boolean, asked: boolean): 'register' | 'unregister' | 'keep' {
  if (active === asked) return 'keep';
  return active ? 'register' : 'unregister';
}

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
 * The pill: who is using what, and Stop with the key that stops now: Esc while a list of steps
 * runs, the stop key (`key`, its label, when the shell holds it) between two lists. `show` gives
 * back where the pill is in its window, which the daemon is told: while input is held, a click on
 * the pill stops the run there.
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
main:not(.key) kbd{display:none}main:not(.key) a{padding-right:12px}
@media(prefers-reduced-motion:reduce){main{transition:opacity 200ms;translate:0 0}a{transition:none}}`,
    `
const m=document.querySelector('main');
m.addEventListener('mouseenter',()=>{document.title='${OVER_PILL}'});m.addEventListener('mouseleave',()=>{document.title='Noyce'});
function show(s){m.classList.toggle('on',!!s.active);m.classList.toggle('busy',!!s.locked);
if(s.active)document.getElementById('say').textContent=s.text;
const a=document.getElementById('stop'),k=s.locked?'Esc':(s.key||'');
m.classList.toggle('key',!!k);a.querySelector('kbd').textContent=k;
if(k)a.setAttribute('aria-keyshortcuts',s.locked?'Escape':'${STOP_KEY}');else a.removeAttribute('aria-keyshortcuts');
const r=m.getBoundingClientRect();return[Math.floor(r.left),Math.floor(r.top),Math.ceil(r.width),Math.ceil(r.height)]}`,
  );
}

/**
 * The question card: each question's header and text, and its options as buttons with what each
 * means beside it. The first option is the main one. Everything is written as text, never as
 * HTML: the question names windows of other apps. A choice goes to `PICK_ADDRESS`; the shell
 * keeps what is picked and says it back through `show`, which gives back the card's height.
 * For `wait` milliseconds the options are dimmed and take no click; the shell does not take one
 * sooner either, whatever the page does.
 */
export function askPage(): string {
  return page(
    '<main><div id="all"></div><p id="note" role="status"></p></main>',
    `
main{box-sizing:border-box;width:100%;padding:12px 14px 14px;border-radius:14px;background:rgba(14,18,14,.96);color:#eef5ea;border:1px solid rgba(134,239,172,.32);opacity:0;transition:opacity 220ms ease-out}
main.shown{opacity:1}
section+section{margin-top:12px;padding-top:12px;border-top:1px solid rgba(134,239,172,.18)}
h2{margin:0 0 4px;font-size:11px;font-weight:600;letter-spacing:.02em;color:#86efac}
p{margin:0;overflow-wrap:anywhere}
.choices{display:grid;grid-template-columns:fit-content(60%) 1fr;gap:6px 10px;align-items:center;margin-top:10px}
a{display:flex;align-items:center;justify-content:center;box-sizing:border-box;min-height:28px;padding:4px 14px;border-radius:14px;border:1px solid rgba(134,239,172,.32);color:#eef5ea;font-weight:600;text-align:center;text-decoration:none;overflow-wrap:anywhere;cursor:default;transition:background 120ms,scale 120ms ease-out,opacity 160ms ease-out}
a:hover{background:rgba(134,239,172,.14)}a:active{scale:.97}
a.first{background:#eef5ea;color:#0e120e;border-color:transparent}a.first:hover{background:#fff}
a.picked,a.picked:hover{background:#4ade80;color:#0e120e;border-color:transparent}
small{font-size:12px;color:#a9b8a7;overflow-wrap:anywhere}
main.busy a,main.wait a{pointer-events:none;opacity:.5}
#note{margin-top:10px;font-size:12px;color:#a9b8a7}#note.bad{color:#fca5a5}#note:empty{display:none}
@media(prefers-reduced-motion:reduce){main{transition:opacity 200ms}a{transition:none}}`,
    `
const m=document.querySelector('main'),all=document.getElementById('all'),note=document.getElementById('note');let timer=0;
function el(tag,text,name){const e=document.createElement(tag);e.textContent=text;if(name)e.className=name;return e}
function show(s){
all.replaceChildren(...s.questions.map((q,i)=>{
const part=document.createElement('section'),choices=el('div','','choices');
if(q.header)part.append(el('h2',q.header));
part.append(el('p',q.text),choices);
q.options.forEach((o,j)=>{
const a=el('a',o.label,(j===0?'first ':'')+(s.picked[i]===j?'picked':''));
a.href='${PICK_ADDRESS}?q='+i+'&o='+j;a.draggable=false;a.setAttribute('role','button');
if(s.questions.length>1)a.setAttribute('aria-pressed',String(s.picked[i]===j));
choices.append(a,el('small',o.description));
});
return part}));
m.classList.toggle('busy',!!s.sending);note.textContent=s.note;note.classList.toggle('bad',!!s.failed);
clearTimeout(timer);m.classList.toggle('wait',s.wait>0);if(s.wait>0)timer=setTimeout(()=>m.classList.remove('wait'),s.wait);
m.classList.add('shown');
return Math.ceil(m.getBoundingClientRect().height)}`,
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

/** Posts JSON to the daemon at `url`; resolves to whether it was taken (200). Never throws. */
function post(url: string, path: string, content: unknown): Promise<boolean> {
  return new Promise(resolve => {
    let parsed: URL;
    try { parsed = new URL(url); } catch { resolve(false); return; }
    const body = JSON.stringify(content);
    const request = httpRequest({ hostname: '127.0.0.1', port: parsed.port, path, method: 'POST', timeout: 5000, headers: { Authorization: `Bearer ${parsed.searchParams.get('token')}`, Host: `127.0.0.1:${parsed.port}`, 'Content-Type': 'application/json', 'Content-Length': Buffer.byteLength(body) } }, response => {
      response.resume();
      response.on('end', () => resolve(response.statusCode === 200));
      response.on('error', () => resolve(false));
    });
    request.on('timeout', () => request.destroy());
    request.on('error', () => resolve(false));
    request.end(body);
  });
}

/** Sends one command to the daemon; resolves to whether it was taken. Never throws. */
export function tellDaemon(url: string, command: Record<string, unknown>): Promise<boolean> {
  return post(url, '/api/v1/command', command);
}

/** Answers a waiting card; resolves to whether the daemon took it. Never throws. */
export function answerAsk(url: string, id: string, answers: AskAnswer[]): Promise<boolean> {
  return post(url, `/api/v1/approvals/${encodeURIComponent(id)}/answer`, { answers });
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
  /** A clock in milliseconds that only goes forward; the shell's own when left out. */
  now?: () => number;
  /** System-wide keys (Electron's `globalShortcut`). Without it there is no stop key. */
  keys?: { register: (key: string, pressed: () => void) => boolean; unregister: (key: string) => void };
}

/**
 * Draws the overlay from the daemon's statuses. `update(null)` (no daemon, or nobody has the
 * screen) takes everything away. Stop in the pill tells the daemon, which ends the run, gives
 * the person their mouse and keyboard back and takes the agent's timed permission away. The stop
 * key does the same, and is held only while an agent has the screen. When another program has
 * the key it is left alone: the pill, the console and the phone still stop.
 *
 * The question card follows `ask` by itself, so it shows before the agent has the screen too. It
 * goes when the card is answered, here or anywhere else. A click in its first `ASK_GUARD_MS` is
 * not an answer: the card came up under a pointer that was busy with something else.
 */
export function desktopOverlay(host: OverlayHost): { update: (status: DesktopStatus | null) => void; close: () => void } {
  let glow: BrowserWindow | null = null;
  let pill: BrowserWindow | null = null;
  let shownOn = -1;
  let told = '';
  let asked = false;
  let held = false;
  const stopNow = (): void => {
    void tellDaemon(host.url(), { type: 'desktop_stop' }).then(taken => { if (!taken) host.log('could not tell the daemon to stop computer use'); });
  };
  const holdKey = (active: boolean): void => {
    const step = stopKeyStep(active, asked);
    if (step === 'keep') return;
    asked = active;
    if (step === 'register') {
      try { held = host.keys?.register(STOP_KEY, stopNow) === true; } catch { held = false; }
    } else if (held) {
      held = false;
      try { host.keys?.unregister(STOP_KEY); } catch { /* It is not ours any more. */ }
    }
  };
  /** Shows the state in a layer; resolves to what its page gives back, or null. */
  const run = (window: BrowserWindow | null, state: unknown): Promise<unknown> => {
    if (!window || window.isDestroyed()) return Promise.resolve(null);
    return window.webContents.executeJavaScript(`show(${JSON.stringify(state)})`).catch(() => null);
  };
  /**
   * Shows the state in a layer once its page is there. A click in a layer starts a navigation the
   * shell stops: the layer is loading for a moment then, and never finishes, so a page that was
   * there once is not waited for again.
   */
  const loaded = new WeakSet<BrowserWindow>();
  const ready = (window: BrowserWindow | null, state: unknown): Promise<unknown> => new Promise(resolve => {
    if (!window || window.isDestroyed()) resolve(null);
    else if (loaded.has(window) || !window.webContents.isLoading()) { loaded.add(window); resolve(run(window, state)); }
    else window.webContents.once('did-finish-load', () => { loaded.add(window); resolve(run(window, state)); });
  });
  let card: BrowserWindow | null = null;
  let cardOn = -1;
  let cardArea = { x: 0, y: 0, width: 0, height: 0 };
  let asking: DesktopAsk | null = null;
  let picked: Record<string, string> = {};
  let sending = false;
  let failed = false;
  /** The card the daemon took an answer for: not shown again while a status still carries it. */
  let answered = '';
  let drawn = '';
  /** When the card came up where it is now, for the card it shows now; null until it is drawn. */
  let shownAt: number | null = null;
  const now = host.now ?? ((): number => performance.now());
  const shutAsk = (): void => {
    if (card && !card.isDestroyed()) card.destroy();
    card = null;
    cardOn = -1;
    asking = null;
    picked = {};
    sending = failed = false;
    drawn = '';
    shownAt = null;
  };
  const drawAsk = (): void => {
    const ask = asking;
    const shown = card;
    if (!ask || !shown) return;
    const open = ask.questions.some(question => !Object.hasOwn(picked, question.id));
    const state = {
      questions: ask.questions,
      picked: ask.questions.map(question => question.options.findIndex(option => Object.hasOwn(picked, question.id) && option.label === picked[question.id])),
      sending, failed,
      note: failed ? ASK_FAILED : ask.questions.length > 1 && open ? ASK_HINT : '',
      wait: askWait(shownAt, now()),
    };
    // The same card is not written again: a status comes with every step, and a page rebuilt
    // under the pointer would lose a click. The time left to wait is not what makes it another.
    const key = `${ask.id} ${JSON.stringify({ ...state, wait: 0 })}`;
    if (key === drawn) return;
    drawn = key;
    const area = cardArea;
    void ready(shown, state).then(height => {
      if (shown !== card || shown.isDestroyed()) return;
      // The person can see it from here on: the wait counts from now.
      if (shownAt === null && asking?.id === ask.id) shownAt = now();
      if (typeof height !== 'number' || !(height > 0)) return;
      // Only as big as the card, so nothing beside it is kept from the app below.
      shown.setBounds(askPlace(area, height));
    });
  };
  const pick = (event: { preventDefault: () => void }, address: string): void => {
    event.preventDefault();
    const ask = asking;
    if (!ask || sending || !address.startsWith(`${PICK_ADDRESS}?`)) return;
    // Too soon after the card came up: the click was meant for what was there before.
    if (askWait(shownAt, now()) > 0) return;
    const at = new URLSearchParams(address.slice(PICK_ADDRESS.length + 1));
    const question = ask.questions[Number.parseInt(at.get('q') ?? '', 10)];
    const option = question?.options[Number.parseInt(at.get('o') ?? '', 10)];
    if (!question || !option) return;
    picked = { ...picked, [question.id]: option.label };
    failed = false;
    const answers = askAnswers(ask, picked);
    if (answers) {
      sending = true;
      void answerAsk(host.url(), ask.id, answers).then(taken => {
        // Answered elsewhere meanwhile, or another card: this one is not ours to touch.
        if (asking?.id !== ask.id) return;
        if (taken) { answered = ask.id; shutAsk(); return; }
        sending = false;
        failed = true;
        host.log('could not send the answer to a computer use question');
        drawAsk();
      });
    }
    drawAsk();
  };
  const showAsk = (status: DesktopStatus | null): void => {
    const ask = status?.ask ?? null;
    if (!ask || ask.id === answered) { shutAsk(); return; }
    const display = host.displayAt(status?.window ?? null);
    if (ask.id !== asking?.id) { picked = {}; sending = failed = false; shownAt = null; }
    if (!card || card.isDestroyed() || display.id !== cardOn) {
      if (card && !card.isDestroyed()) card.destroy();
      cardOn = display.id;
      cardArea = display.workArea;
      drawn = '';
      shownAt = null;
      // Never click-through: the window is the card. Its height is set once the page has measured it.
      card = host.open(askPlace(cardArea, 70 + ask.questions.length * 150), false);
      card.webContents.on('will-navigate', pick);
      card.webContents.setWindowOpenHandler(() => ({ action: 'deny' }));
      void card.loadURL(askPage()).catch(() => {});
    }
    asking = ask;
    drawAsk();
  };
  const shut = (): void => {
    for (const window of [glow, pill]) if (window && !window.isDestroyed()) window.destroy();
    glow = pill = null;
    shownOn = -1;
    if (told) { told = ''; void tellDaemon(host.url(), { type: 'desktop_overlay', stop_area: null, pid: host.pid }); }
  };
  /** Takes away what follows `active`: the glow, the pill and the stop key. */
  const closeRun = (): void => { holdKey(false); shut(); };
  const close = (): void => { closeRun(); shutAsk(); };
  const openOn = (display: Display): void => {
    shut();
    shownOn = display.id;
    glow = host.open({ x: display.bounds.x, y: display.bounds.y, width: display.bounds.width, height: display.bounds.height }, true);
    pill = host.open(pillPlace(display.workArea), false);
    const stop = (event: { preventDefault: () => void }, address: string): void => {
      event.preventDefault();
      if (address === STOP_ADDRESS) stopNow();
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
    showRun(status);
    showAsk(status);
  };
  const showRun = (status: DesktopStatus | null): void => {
    if (!status?.active) { closeRun(); return; }
    holdKey(true);
    const display = host.displayAt(status.window);
    if (display.id !== shownOn) openOn(display);
    const scale = display.scaleFactor;
    const local = (box: Box | null): Box | null => {
      if (!box) return null;
      const points = host.points ? host.points(box) : toPoints(box, host.platform, scale);
      return { ...points, x: points.x - display.bounds.x, y: points.y - display.bounds.y };
    };
    void ready(glow, { active: true, locked: status.locked, window: local(status.window), target: local(status.target), op: status.op, pointer: status.pointer, seq: status.seq });
    const shown = pill;
    void ready(pill, { active: true, locked: status.locked, text: pillText(status), key: held ? stopKeyLabel(host.platform) : '' }).then(place => {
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
