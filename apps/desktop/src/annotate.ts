/**
 * Annotate: notes the user pins on a page in the browser pane, sent to the chat's agent.
 *
 * The page script runs in its own isolated JavaScript world (like a browser extension's content
 * script): it shares the page's DOM but none of its JavaScript, so the page's own scripts cannot
 * read the notes, call into it or fake its events. Its drawing lives in a closed shadow root.
 * The pure helpers below are also the page script's math, so tests cover what the page runs.
 */

/** The isolated world the Annotate script runs in. 0 is the page itself and 999 is Electron's preload world. */
export const ANNOTATE_WORLD = 1077;
/** Most notes one page can hold before they are sent. */
export const MAX_NOTES = 20;

export interface Rect { x: number; y: number; width: number; height: number }
export interface Size { width: number; height: number }

/** Where a note's number pin sits: on the top-right corner of its element or area, kept inside the page. Null when it is scrolled out of sight. */
export function pinPosition(rect: Rect, viewport: Size, size = 22): { left: number; top: number } | null {
  if (rect.width <= 0 && rect.height <= 0) return null;
  if (rect.x + rect.width < 0 || rect.y + rect.height < 0 || rect.x > viewport.width || rect.y > viewport.height) return null;
  const left = Math.min(Math.max(rect.x + rect.width - size / 2, 2), Math.max(2, viewport.width - size - 2));
  const top = Math.min(Math.max(rect.y - size / 2, 2), Math.max(2, viewport.height - size - 2));
  return { left: Math.round(left), top: Math.round(top) };
}

/** Where the note box opens: under the selection, above it when there is no room, otherwise over its top. Always fully inside the page. */
export function notePlacement(anchor: Rect, box: Size, viewport: Size, gap = 8): { left: number; top: number; side: 'below' | 'above' | 'over' } {
  const below = anchor.y + anchor.height + gap;
  const above = anchor.y - gap - box.height;
  let top: number;
  let side: 'below' | 'above' | 'over';
  if (below + box.height <= viewport.height - gap) { top = below; side = 'below'; }
  else if (above >= gap) { top = above; side = 'above'; }
  else { top = Math.min(Math.max(anchor.y + gap, gap), viewport.height - box.height - gap); side = 'over'; }
  const left = Math.min(Math.max(anchor.x, gap), viewport.width - box.width - gap);
  return { left: Math.round(Math.max(0, left)), top: Math.round(Math.max(0, top)), side };
}

/**
 * The part of the page to capture for a note, in the view's own units.
 * `rect` and `viewport` are CSS pixels from the page (getBoundingClientRect, innerWidth). Page zoom
 * scales CSS pixels into the view's units, which capturePage takes; it then returns the picture at
 * the screen's device-pixel ratio by itself. Parts outside the visible page are cut off (`clipped`).
 */
export function captureRect(rect: Rect, viewport: Size, zoom: number, pad = 0): { rect: Rect; clipped: boolean } | null {
  const values = [rect.x, rect.y, rect.width, rect.height, viewport.width, viewport.height];
  if (!values.every(Number.isFinite)) return null;
  const z = Number.isFinite(zoom) && zoom > 0 ? zoom : 1;
  const want = { x1: rect.x - pad, y1: rect.y - pad, x2: rect.x + rect.width + pad, y2: rect.y + rect.height + pad };
  const x1 = Math.max(0, want.x1);
  const y1 = Math.max(0, want.y1);
  const x2 = Math.min(viewport.width, want.x2);
  const y2 = Math.min(viewport.height, want.y2);
  if (x2 - x1 < 1 || y2 - y1 < 1) return null;
  const left = Math.floor(x1 * z);
  const top = Math.floor(y1 * z);
  const clipped = rect.x < 0 || rect.y < 0 || rect.x + rect.width > viewport.width || rect.y + rect.height > viewport.height;
  return { rect: { x: left, y: top, width: Math.max(1, Math.ceil(x2 * z) - left), height: Math.max(1, Math.ceil(y2 * z) - top) }, clipped };
}

/** Colours for the note box and pins, taken from the app's own theme. Anything that is not a plain colour falls back. */
export interface AnnotateColors { accent: string; onAccent: string; surface: string; text: string; muted: string; line: string }
const FALLBACK: AnnotateColors = { accent: '#ff4d00', onAccent: '#050505', surface: '#17121a', text: '#fff1e0', muted: '#b8a797', line: '#3a2e3d' };
export function annotateColors(raw: unknown): AnnotateColors {
  const input = raw && typeof raw === 'object' ? raw as Record<string, unknown> : {};
  const out = { ...FALLBACK };
  for (const key of Object.keys(FALLBACK) as (keyof AnnotateColors)[]) {
    const value = typeof input[key] === 'string' ? (input[key] as string).trim() : '';
    if (/^#[0-9a-f]{3,8}$/i.test(value) || /^rgba?\(\s*[\d.\s,%]+\)$/i.test(value)) out[key] = value;
  }
  return out;
}

/** The page script. It must not use anything from outside itself: it is sent to the page as source text. */
function annotatePage(pinAt: typeof pinPosition, placeNote: typeof notePlacement, colors: AnnotateColors, maxNotes: number) {
  type Pin = { id: string; n: number; kind: 'element' | 'area'; note: string; el: Element | null; area: Rect | null; ready: boolean };
  type Pending = { kind: 'element' | 'area'; el: Element | null; area: Rect | null; rect: Rect; editing: Pin | null };
  const g = window as unknown as Record<string, unknown>;
  const existing = g.__noyceAnnotate as { start(): void } | undefined;
  if (existing) return existing;

  const host = document.createElement('div');
  host.style.cssText = 'all:initial;position:fixed;inset:0;z-index:2147483647;pointer-events:none;contain:strict;';
  const root = host.attachShadow({ mode: 'closed' });
  const font = "Inter, system-ui, -apple-system, 'Segoe UI', sans-serif";
  const css = `
    :host { all: initial; }
    * { box-sizing: border-box; }
    .shield { position: fixed; inset: 0; pointer-events: auto; cursor: crosshair; display: none; touch-action: none; }
    .on .shield { display: block; }
    .hidden .hover, .hidden .drag, .hidden .note, .hidden .pins { visibility: hidden; }
    .hover { position: fixed; display: none; outline: 2px solid ${colors.accent}; outline-offset: 1px; border-radius: 2px; pointer-events: none; }
    .hover .tag { position: absolute; left: -3px; bottom: calc(100% + 4px); max-width: 260px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap;
      padding: 2px 6px; border-radius: 4px; background: ${colors.accent}; color: ${colors.onAccent}; font: 600 11px/16px ui-monospace, 'JetBrains Mono', monospace; }
    .hover.below .tag { bottom: auto; top: calc(100% + 4px); }
    .hover.picked .tag { display: none; }
    .drag { position: fixed; display: none; border: 1.5px dashed ${colors.accent}; border-radius: 3px; pointer-events: none; }
    .pin { position: fixed; width: 22px; height: 22px; border: 2px solid ${colors.onAccent}; border-radius: 50%; padding: 0; background: ${colors.accent}; color: ${colors.onAccent};
      font: 700 11px/18px ${font}; text-align: center; box-shadow: 0 1px 4px rgb(0 0 0 / .4); pointer-events: none; cursor: pointer; }
    .on .pin { pointer-events: auto; }
    .pin:focus-visible { outline: 2px solid ${colors.text}; outline-offset: 2px; }
    .note { position: fixed; display: none; width: 288px; padding: 10px; border: 1px solid ${colors.line}; border-radius: 10px; background: ${colors.surface}; color: ${colors.text};
      box-shadow: 0 12px 32px rgb(0 0 0 / .45); pointer-events: auto; font: 400 13px/1.4 ${font}; cursor: auto; }
    .note .head { display: flex; gap: 6px; align-items: baseline; margin: 0 0 6px; font-size: 12px; color: ${colors.muted}; }
    .note .head b { color: ${colors.text}; font-weight: 600; }
    .note .head span { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; font-family: ui-monospace, 'JetBrains Mono', monospace; }
    .note textarea { display: block; width: 100%; min-height: 64px; max-height: 160px; resize: vertical; margin: 0; padding: 7px 8px; border: 1px solid ${colors.line}; border-radius: 6px;
      background: transparent; color: ${colors.text}; font: inherit; }
    .note textarea:focus { outline: 2px solid ${colors.accent}; outline-offset: 0; border-color: transparent; }
    .note textarea::placeholder { color: ${colors.muted}; }
    .note .row { display: flex; align-items: center; gap: 6px; margin-top: 8px; }
    .note .hint { flex: 1; font-size: 11px; color: ${colors.muted}; }
    .note button { min-height: 28px; padding: 0 10px; border: 1px solid ${colors.line}; border-radius: 6px; background: transparent; color: ${colors.text}; font: 500 12px/1 ${font}; cursor: pointer; }
    .note button.primary { border-color: ${colors.accent}; background: ${colors.accent}; color: ${colors.onAccent}; font-weight: 600; }
    .note button:disabled { opacity: .5; cursor: default; }
    .note button:focus-visible { outline: 2px solid ${colors.accent}; outline-offset: 2px; }
    .note .full { margin: 0; color: ${colors.text}; }
    @media (prefers-reduced-motion: no-preference) { .note { animation: in .12s ease-out; } @keyframes in { from { opacity: 0; transform: translateY(-2px); } } }`;
  // A constructed style sheet still applies on pages whose security policy blocks inline <style>.
  try { const sheet = new CSSStyleSheet(); sheet.replaceSync(css); root.adoptedStyleSheets = [sheet]; }
  catch { const style = document.createElement('style'); style.textContent = css; root.append(style); }
  const markup = document.createElement('template');
  markup.innerHTML = `<div class="layer"><div class="shield"></div><div class="pins"></div><div class="drag"></div><div class="hover"><span class="tag"></span></div>
  <form class="note" role="dialog" aria-label="Note for the agent"><p class="head"><b></b><span></span></p>
    <textarea rows="3" placeholder="What should change?" aria-label="What should change?" maxlength="2000"></textarea>
    <div class="row"><span class="hint">Enter to add</span><button type="button" class="remove">Cancel</button><button type="submit" class="primary">Add</button></div>
  </form></div>`;
  root.append(markup.content);
  const $ = <T extends Element>(selector: string) => root.querySelector(selector) as T;
  const layer = $<HTMLDivElement>('.layer');
  const shield = $<HTMLDivElement>('.shield');
  const hover = $<HTMLDivElement>('.hover');
  const tag = $<HTMLSpanElement>('.tag');
  const drag = $<HTMLDivElement>('.drag');
  const pinsBox = $<HTMLDivElement>('.pins');
  const note = $<HTMLFormElement>('.note');
  const noteTitle = $<HTMLElement>('.note .head b');
  const noteWhat = $<HTMLElement>('.note .head span');
  const field = $<HTMLTextAreaElement>('.note textarea');
  const removeButton = $<HTMLButtonElement>('.note .remove');
  const addButton = $<HTMLButtonElement>('.note .primary');

  const pins = new Map<string, Pin>();
  const outbox: Record<string, unknown>[] = [];
  let active = false;
  let full = false;
  let pending: Pending | null = null;
  let press: { x: number; y: number; id: number } | null = null;
  let hovered: Element | null = null;
  let counter = 0;
  let frame = 0;

  const viewport = () => ({ width: window.innerWidth, height: window.innerHeight });
  const isOurs = (el: Element | null) => !el || el === host;
  const under = (x: number, y: number): Element | null => {
    for (const el of document.elementsFromPoint(x, y)) if (!isOurs(el)) return el;
    return null;
  };
  const rectOf = (el: Element): Rect => { const r = el.getBoundingClientRect(); return { x: r.left, y: r.top, width: r.width, height: r.height }; };
  const nameOf = (el: Element) => {
    let name = el.tagName.toLowerCase();
    if (el.id) name += `#${el.id}`;
    else { const cls = Array.from(el.classList).slice(0, 2).join('.'); if (cls) name += `.${cls}`; }
    return name;
  };
  const cssPath = (el: Element) => {
    const parts: string[] = [];
    let cur: Element | null = el;
    while (cur && cur.nodeType === 1 && parts.length < 6) {
      const test = cur.getAttribute('data-testid');
      if (cur.id && /^[A-Za-z][\w-]*$/.test(cur.id)) { parts.unshift(`${cur.tagName.toLowerCase()}#${cur.id}`); break; }
      if (test && /^[\w-]{1,64}$/.test(test)) { parts.unshift(`[data-testid="${test}"]`); break; }
      let part = cur.tagName.toLowerCase();
      const cls = Array.from(cur.classList).filter((c) => /^[A-Za-z_][\w-]*$/.test(c)).slice(0, 2);
      if (cls.length) part += `.${cls.join('.')}`;
      const parent: Element | null = cur.parentElement;
      if (parent) {
        const same = Array.from(parent.children).filter((child) => child.tagName === cur!.tagName);
        if (same.length > 1) part += `:nth-of-type(${same.indexOf(cur) + 1})`;
      }
      parts.unshift(part);
      if (cur.tagName === 'BODY') break;
      cur = parent;
    }
    return parts.join(' > ');
  };
  // Markup without anything typed into the page: no field values, no password or textarea content, no scripts.
  const markupOf = (el: Element) => {
    const copy = el.cloneNode(true) as Element;
    for (const node of [copy, ...Array.from(copy.querySelectorAll('*'))]) {
      const name = node.tagName.toLowerCase();
      if (name === 'script' || name === 'style' || name === 'noscript' || name === 'template' || name === 'svg') node.replaceChildren();
      if (name === 'textarea') node.textContent = '';
      if (name === 'input' || name === 'select' || name === 'option' || name === 'textarea') {
        const type = (node.getAttribute('type') || '').toLowerCase();
        if (name !== 'input' || !['submit', 'button', 'reset', 'checkbox', 'radio', 'image'].includes(type)) node.removeAttribute('value');
      }
      for (const attr of Array.from(node.attributes)) {
        if (/^on/i.test(attr.name) || attr.name === 'nonce' || attr.name === 'integrity') node.removeAttribute(attr.name);
        else if (attr.value.length > 160) node.setAttribute(attr.name, `${attr.value.slice(0, 120)}...`);
      }
    }
    return copy.outerHTML.replace(/\s+/g, ' ').slice(0, 4000);
  };
  const STYLES = ['display', 'position', 'width', 'height', 'margin', 'padding', 'color', 'background-color', 'font-family', 'font-size', 'font-weight', 'line-height', 'border', 'border-radius', 'gap', 'opacity'];
  const stylesOf = (el: Element) => {
    const cs = getComputedStyle(el);
    const out: Record<string, string> = {};
    for (const key of STYLES) { const value = cs.getPropertyValue(key); if (value) out[key] = value.slice(0, 120); }
    return out;
  };
  const textOf = (el: Element) => ((el as HTMLElement).innerText || el.textContent || '').replace(/\s+/g, ' ').trim().slice(0, 160);

  const place = () => {
    frame = 0;
    const view = viewport();
    for (const pin of pins.values()) {
      const button = pinsBox.querySelector<HTMLButtonElement>(`[data-id="${pin.id}"]`);
      if (!button) continue;
      const rect = pin.el ? (pin.el.isConnected ? rectOf(pin.el) : null) : pin.area ? { ...pin.area, x: pin.area.x - window.scrollX, y: pin.area.y - window.scrollY } : null;
      const at = rect && pin.ready ? pinAt(rect, view) : null;
      button.style.display = at ? 'block' : 'none';
      if (at) { button.style.left = `${at.left}px`; button.style.top = `${at.top}px`; }
    }
    if (pending) {
      const anchor = pending.el && pending.el.isConnected ? rectOf(pending.el) : pending.area ? { ...pending.area, x: pending.area.x - window.scrollX, y: pending.area.y - window.scrollY } : pending.rect;
      const box = { width: note.offsetWidth || 288, height: note.offsetHeight || 150 };
      // Keep the picked spot outlined while its note is written.
      hover.classList.add('picked');
      hover.style.display = 'block';
      hover.style.left = `${anchor.x}px`; hover.style.top = `${anchor.y}px`; hover.style.width = `${anchor.width}px`; hover.style.height = `${anchor.height}px`;
      const at = placeNote(anchor, box, view);
      note.style.left = `${at.left}px`;
      note.style.top = `${at.top}px`;
    }
  };
  const schedule = () => { if (!frame) frame = requestAnimationFrame(place); };

  const showHover = (el: Element | null) => {
    hovered = el;
    if (pending) return;
    hover.classList.remove('picked');
    if (!el) { hover.style.display = 'none'; return; }
    const r = rectOf(el);
    hover.style.display = 'block';
    hover.style.left = `${r.x}px`; hover.style.top = `${r.y}px`; hover.style.width = `${r.width}px`; hover.style.height = `${r.height}px`;
    hover.classList.toggle('below', r.y < 24);
    tag.textContent = full ? `${maxNotes} notes is the most. Send or remove some first.` : nameOf(el);
  };

  const openNote = (next: Pending, text = '') => {
    pending = next;
    const editing = next.editing;
    noteTitle.textContent = editing ? `Note ${editing.n}` : 'New note';
    noteWhat.textContent = next.kind === 'area' ? 'Area' : next.el ? nameOf(next.el) : '';
    field.value = text;
    removeButton.textContent = editing ? 'Remove' : 'Cancel';
    addButton.textContent = editing ? 'Save' : 'Add';
    addButton.disabled = !text.trim();
    note.style.display = 'block';
    place();
    field.focus();
  };
  const closeNote = () => { pending = null; note.style.display = 'none'; field.value = ''; hover.style.display = 'none'; hover.classList.remove('picked'); };

  const commit = () => {
    const current = pending;
    const text = field.value.trim().slice(0, 2000);
    if (!current || !text) return;
    if (current.editing) {
      current.editing.note = text;
      outbox.push({ type: 'update', id: current.editing.id, note: text });
      closeNote();
      return;
    }
    const id = `n${Date.now().toString(36)}${(counter++).toString(36)}`;
    const pin: Pin = { id, n: pins.size + 1, kind: current.kind, note: text, el: current.el, area: current.area, ready: false };
    pins.set(id, pin);
    const button = document.createElement('button');
    button.type = 'button';
    button.className = 'pin';
    button.dataset.id = id;
    button.textContent = String(pin.n);
    button.setAttribute('aria-label', `Note ${pin.n}`);
    button.style.display = 'none';
    pinsBox.append(button);
    const event: Record<string, unknown> = { type: 'add', id, kind: current.kind, note: text };
    if (current.el) Object.assign(event, { selector: cssPath(current.el), tagName: current.el.tagName.toLowerCase(), markup: markupOf(current.el), styles: stylesOf(current.el), text: textOf(current.el) });
    closeNote();
    // Hide the drawing, let two frames paint, then hand the note over so its picture is of the page alone.
    layer.classList.add('hidden');
    requestAnimationFrame(() => requestAnimationFrame(() => outbox.push(event)));
  };

  note.addEventListener('submit', (event) => { event.preventDefault(); commit(); });
  const onRemove = () => {
    const editing = pending?.editing;
    if (editing) { removePin(editing.id); outbox.push({ type: 'remove', id: editing.id }); }
    closeNote();
  };
  const onPin = (id: string | undefined) => {
    const pin = id ? pins.get(id) : undefined;
    if (!pin || !active) return;
    const rect = pin.el ? rectOf(pin.el) : pin.area ? { ...pin.area, x: pin.area.x - window.scrollX, y: pin.area.y - window.scrollY } : { x: 0, y: 0, width: 0, height: 0 };
    openNote({ kind: pin.kind, el: pin.el, area: pin.area, rect, editing: pin }, pin.note);
  };
  const onMove = (event: PointerEvent) => {
    if (press) {
      const x = Math.min(press.x, event.clientX); const y = Math.min(press.y, event.clientY);
      const w = Math.abs(event.clientX - press.x); const h = Math.abs(event.clientY - press.y);
      if (w > 6 || h > 6) {
        hover.style.display = 'none';
        drag.style.display = 'block';
        drag.style.left = `${x}px`; drag.style.top = `${y}px`; drag.style.width = `${w}px`; drag.style.height = `${h}px`;
      }
      return;
    }
    if (!pending) showHover(under(event.clientX, event.clientY));
  };
  const onDown = (event: PointerEvent) => {
    event.preventDefault();
    if (event.button !== 0) return;
    if (pending) {
      if (field.value.trim()) { field.focus(); return; }
      closeNote();
    }
    press = { x: event.clientX, y: event.clientY, id: event.pointerId };
    shield.setPointerCapture(event.pointerId);
  };
  const onUp = (event: PointerEvent) => {
    if (!press) return;
    const start = press;
    press = null;
    drag.style.display = 'none';
    if (full) return;
    const x = Math.min(start.x, event.clientX); const y = Math.min(start.y, event.clientY);
    const w = Math.abs(event.clientX - start.x); const h = Math.abs(event.clientY - start.y);
    if (w > 6 || h > 6) {
      const rect = { x, y, width: w, height: h };
      openNote({ kind: 'area', el: null, area: { ...rect, x: x + window.scrollX, y: y + window.scrollY }, rect, editing: null });
      return;
    }
    const el = under(event.clientX, event.clientY);
    if (el) openNote({ kind: 'element', el, area: null, rect: rectOf(el), editing: null });
  };
  // Scrolling still works: the wheel moves whatever would have scrolled under the pointer.
  const onWheel = (event: WheelEvent) => {
    const scale = event.deltaMode === 1 ? 16 : event.deltaMode === 2 ? window.innerHeight : 1;
    let el = under(event.clientX, event.clientY);
    while (el && el !== document.body && el !== document.documentElement) {
      const cs = getComputedStyle(el);
      const canY = /(auto|scroll|overlay)/.test(cs.overflowY) && el.scrollHeight > el.clientHeight;
      const canX = /(auto|scroll|overlay)/.test(cs.overflowX) && el.scrollWidth > el.clientWidth;
      if ((canY && event.deltaY) || (canX && event.deltaX)) break;
      el = el.parentElement;
    }
    const target = el && el !== document.body && el !== document.documentElement ? el : (document.scrollingElement || document.documentElement);
    target.scrollBy({ left: event.deltaX * scale, top: event.deltaY * scale });
  };
  // Every event aimed at the drawing is stopped at the window, before the page's own listeners on
  // the document or its elements see it: the page never learns of clicks on the shield or keys typed
  // into a note. Default actions (typing, focus, form submit) still happen; the handlers run from here.
  const guard = (event: Event) => {
    if (event.target !== host) return;
    event.stopImmediatePropagation();
    if (!event.isTrusted) return;
    const type = event.type;
    if (type === 'wheel') { event.preventDefault(); onWheel(event as WheelEvent); return; }
    if (type === 'keydown') {
      const key = event as KeyboardEvent;
      if (root.activeElement === field && key.key === 'Enter' && !key.shiftKey && !key.isComposing) { event.preventDefault(); commit(); }
      return;
    }
    if (type === 'input') { addButton.disabled = !field.value.trim(); return; }
    if (!(event instanceof MouseEvent)) return;
    const inside = event.detail === 0 && type === 'click' ? root.activeElement : root.elementFromPoint(event.clientX, event.clientY);
    const inNote = !!inside && note.contains(inside);
    if (type === 'click') {
      if (inside && removeButton.contains(inside)) onRemove();
      else if (inside && (inside as HTMLElement).closest?.('.pin')) onPin((inside as HTMLElement).closest<HTMLElement>('.pin')?.dataset.id);
      if (!inNote) event.preventDefault();
      return;
    }
    if (!(event instanceof PointerEvent)) { if (!inNote) event.preventDefault(); return; }
    if (press || (!inNote && !(inside as HTMLElement | null)?.closest?.('.pin'))) {
      if (type === 'pointermove') onMove(event);
      else if (type === 'pointerdown') onDown(event);
      else if (type === 'pointerup') onUp(event);
      else if (type === 'pointerleave' && !press) showHover(null);
    }
  };
  const GUARDED = ['pointerdown', 'pointermove', 'pointerup', 'pointercancel', 'pointerover', 'pointerout', 'pointerenter', 'pointerleave',
    'mousedown', 'mousemove', 'mouseup', 'mouseover', 'mouseout', 'click', 'dblclick', 'auxclick', 'contextmenu', 'wheel',
    'keydown', 'keyup', 'keypress', 'beforeinput', 'input', 'compositionstart', 'compositionupdate', 'compositionend',
    'focusin', 'focusout', 'paste', 'copy', 'cut', 'select', 'selectstart', 'dragstart', 'touchstart', 'touchmove', 'touchend'];
  for (const type of GUARDED) window.addEventListener(type, guard, { capture: true, passive: false });

  window.addEventListener('scroll', () => { schedule(); if (hovered && !pending) showHover(hovered); }, { capture: true, passive: true });
  window.addEventListener('resize', schedule);
  const tick = window.setInterval(schedule, 500);

  function removePin(id: string) {
    pins.delete(id);
    pinsBox.querySelector(`[data-id="${id}"]`)?.remove();
  }

  const api = {
    start() { active = true; if (!host.isConnected) document.documentElement.append(host); layer.classList.add('on'); schedule(); return true; },
    stop() { active = false; press = null; closeNote(); showHover(null); drag.style.display = 'none'; layer.classList.remove('on'); return false; },
    /** Notes added, changed or removed since the last call, and the page size. */
    drain() { return { events: outbox.splice(0), viewport: viewport() }; },
    /** Where a note is right now, in CSS pixels of the visible page, with the page size. */
    where(id: string) {
      const pin = pins.get(id);
      if (!pin) return null;
      const rect = pin.el ? (pin.el.isConnected ? rectOf(pin.el) : null) : pin.area ? { ...pin.area, x: pin.area.x - window.scrollX, y: pin.area.y - window.scrollY } : null;
      return rect ? { rect, viewport: viewport() } : null;
    },
    /** Shows the drawing again after a picture; numbers and texts come from the app, which owns the list. */
    render(list: { id: string; n: number; note: string }[], isFull: boolean) {
      full = isFull;
      const keep = new Set(list.map((item) => item.id));
      for (const id of Array.from(pins.keys())) if (!keep.has(id)) removePin(id);
      for (const item of list) {
        const pin = pins.get(item.id);
        if (!pin) continue;
        pin.n = item.n; pin.note = item.note; pin.ready = true;
        const button = pinsBox.querySelector<HTMLElement>(`[data-id="${item.id}"]`);
        if (button) { button.textContent = String(item.n); button.setAttribute('aria-label', `Note ${item.n}: ${item.note.slice(0, 80)}`); }
      }
      layer.classList.remove('hidden');
      place();
      return true;
    },
    /** Escape closes the open note first, then leaves Annotate. */
    escape() { if (pending) { closeNote(); return 'note'; } return 'exit'; },
    dispose() {
      api.stop();
      window.clearInterval(tick);
      for (const type of GUARDED) window.removeEventListener(type, guard, { capture: true });
      host.remove();
      pins.clear();
      delete g.__noyceAnnotate;
      return true;
    },
  };
  g.__noyceAnnotate = api;
  return api;
}

/** Source text that installs the page script (once per page) and runs `call` on it. */
export function annotateScript(colors: AnnotateColors, call: string): string {
  return `(() => { const api = (${annotatePage.toString()})(${pinPosition.toString()}, ${notePlacement.toString()}, ${JSON.stringify(colors)}, ${MAX_NOTES}); return api.${call}; })()`;
}

/** Runs `call` on the page script only if the page still has it; null when it does not. */
export function annotateCall(call: string): string {
  return `(() => { const api = window.__noyceAnnotate; return api ? api.${call} : null; })()`;
}
