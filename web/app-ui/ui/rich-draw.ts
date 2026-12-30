// Draws the formulas (KaTeX) and diagrams (Mermaid) that rich-markdown.ts found. The libraries are
// served by Noyce (/vendor) and load the first time a reply has one; nothing comes from elsewhere.
// Both sources are written by an agent, so neither is trusted: KaTeX runs with its commands for
// links and pictures off, and Mermaid runs in a worker that is stopped when it takes too long.

import { effectiveLight, watchEffectiveTheme } from '../../lib/theme';

/** How long one diagram may take once its library has loaded. */
const TIME_LIMIT_MS = 8000;
const DIAGRAM_CHARS = 20_000;
/** Formulas drawn in one reply; more stay text. */
const MOST_FORMULAS = 500;
const KEPT = 100;

type Katex = { renderToString(tex: string, options: object): string };
let katex: Katex | null = null;
let katexLoading: Promise<Katex> | null = null;

function element(tag: 'script' | 'link', attributes: Record<string, string>): Promise<void> {
  return new Promise((resolve, reject) => {
    const node = Object.assign(document.createElement(tag), attributes);
    node.onload = () => resolve();
    node.onerror = () => { node.remove(); reject(new Error('could not be loaded')); };
    document.head.append(node);
  });
}

function loadKatex(): Promise<Katex> {
  katexLoading ??= Promise.all([
    element('link', { rel: 'stylesheet', href: '/vendor/katex.min.css' }),
    element('script', { src: '/vendor/katex.min.js' }),
  ]).then(() => (katex = (window as unknown as { katex: Katex }).katex))
    .catch((error: unknown) => { katexLoading = null; throw error; });
  return katexLoading;
}

/** Keeps the newest results, so a reply that is drawn again (it is still being written) does not flicker. */
function remember<T>(cache: Map<string, T>, key: string, value: T): T {
  cache.set(key, value);
  if (cache.size > KEPT) cache.delete(cache.keys().next().value!);
  return value;
}

const formulas = new Map<string, string | null>();

function drawFormula(el: HTMLElement, lib: Katex): void {
  if (el.classList.contains('drawn') || el.classList.contains('broken')) return;
  const tex = el.dataset.tex ?? '';
  const display = el.classList.contains('math-display');
  const key = `${display}${tex}`;
  let html = formulas.get(key);
  if (html === undefined) {
    try {
      html = lib.renderToString(tex, { displayMode: display, throwOnError: true, trust: false, strict: 'ignore', maxSize: 40, maxExpand: 500 });
    } catch {
      html = null;
    }
    remember(formulas, key, html);
  }
  if (html === null) {
    el.classList.add('broken');
    el.title = 'This formula could not be drawn, so it shows as written.';
    return;
  }
  const out = document.createElement('span');
  out.dataset.drawn = '';
  out.innerHTML = html;
  el.append(out);
  el.classList.add('drawn');
}

type Drawn = { svg: string } | { error: string };
const diagrams = new Map<string, Drawn>();
/** Being drawn now: a reply that grows meanwhile waits for the same drawing instead of asking again. */
const drawing = new Map<string, Promise<Drawn>>();
let worker: Promise<Worker> | null = null;
let queue: Promise<unknown> = Promise.resolve();
let sequence = 0;

function startWorker(): Promise<Worker> {
  worker ??= new Promise<Worker>((resolve, reject) => {
    const made = new Worker('/vendor/mermaid-worker.js');
    made.onmessage = () => resolve(made);
    made.onerror = () => { made.terminate(); worker = null; reject(new Error('the diagram library could not be loaded')); };
  });
  return worker;
}

/** One diagram at a time, in the worker; a worker that runs past the limit is stopped and replaced. */
function drawInWorker(source: string, dark: boolean): Promise<Drawn> {
  const run = async (): Promise<Drawn> => {
    const running = await startWorker();
    const id = `noyce-diagram-${++sequence}`;
    return new Promise<Drawn>((resolve) => {
      const stop = (error: string) => { window.clearTimeout(timer); running.terminate(); worker = null; resolve({ error }); };
      const timer = window.setTimeout(() => stop('it took too long to draw'), TIME_LIMIT_MS);
      running.onmessage = (event: MessageEvent<{ id?: string; svg?: string; error?: string }>) => {
        if (event.data.id !== id) return;
        window.clearTimeout(timer);
        resolve(event.data.svg ? { svg: event.data.svg } : { error: event.data.error || 'it could not be read' });
      };
      running.onerror = () => stop('it could not be drawn');
      running.postMessage({ id, source, dark });
    });
  };
  const result = queue.then(run, run);
  queue = result.catch(() => undefined);
  return result;
}

/**
 * The drawing as elements of this page, with anything that could run, load or leave it taken out.
 * Mermaid already refuses these; this is the second lock, should it ever miss one.
 */
export function safeSvg(text: string): SVGSVGElement | null {
  const root = new DOMParser().parseFromString(text, 'image/svg+xml').documentElement;
  if (root.localName !== 'svg') return null;
  for (const node of [root, ...root.querySelectorAll('*')]) {
    if (/^(script|style|foreignObject|iframe|image|feImage|animate|set)$/i.test(node.localName)) { node.remove(); continue; }
    for (const { name, value } of [...node.attributes]) {
      // CSS also loads through image-set() and src(), and an escape (u\72l) spells url() unseen.
      if (/^on/i.test(name) || (/(^|:)href$/i.test(name) && !value.startsWith('#')) || /url\(\s*(?!['"]?#)|\\|image-set|cross-fade\(|(^|[^\w-])(src|image)\(/i.test(value)) node.removeAttribute(name);
    }
  }
  return document.importNode(root, true) as unknown as SVGSVGElement;
}

function showDiagram(el: HTMLElement, result: Drawn, dark: boolean): void {
  const note = el.querySelector<HTMLElement>('.diagram-note');
  const view = el.querySelector<HTMLElement>('.diagram-view');
  if (!note || !view) return;
  el.dataset.dark = String(dark);
  const svg = 'svg' in result ? safeSvg(result.svg) : null;
  if (!svg) {
    note.textContent = `This diagram could not be drawn: ${'error' in result ? result.error : 'it could not be read'}.`;
    return;
  }
  // Mermaid calls it one picture, which would hide its words from a screen reader.
  svg.setAttribute('role', 'group');
  if (!svg.hasAttribute('aria-labelledby')) svg.setAttribute('aria-label', 'Diagram');
  const out = document.createElement('div');
  out.dataset.drawn = '';
  out.append(svg);
  view.replaceChildren(out);
  el.classList.add('drawn');
  for (const button of el.querySelectorAll<HTMLButtonElement>('.diagram-source, .diagram-open')) button.hidden = false;
}

async function drawDiagram(el: HTMLElement, alive: () => boolean): Promise<void> {
  const source = el.dataset.diagram ?? '';
  const dark = !effectiveLight();
  if (el.dataset.dark === String(dark)) return;
  const key = `${dark}${source}`;
  let result = diagrams.get(key);
  if (!result) {
    if (source.length > DIAGRAM_CHARS) result = { error: 'it is too long' };
    else {
      try {
        let asked = drawing.get(key);
        if (!asked) drawing.set(key, asked = drawInWorker(source, dark).finally(() => drawing.delete(key)));
        result = await asked;
      } catch (error) {
        // Not kept: the library may load next time.
        if (alive()) showDiagram(el, { error: error instanceof Error ? error.message : 'it could not be drawn' }, dark);
        return;
      }
    }
    remember(diagrams, key, result);
  }
  if (alive()) showDiagram(el, result, dark);
}

const onTheme = new Set<() => void>();
let watching = false;

/** Draws what `root` names, now where the library is there already. Returns how to stop. */
export function drawRich(root: HTMLElement): () => void {
  let live = true;
  const alive = () => live && root.isConnected;
  const math = [...root.querySelectorAll<HTMLElement>('[data-tex]')].slice(0, MOST_FORMULAS);
  const drawMath = (lib: Katex) => { if (alive()) for (const el of math) drawFormula(el, lib); };
  if (math.length) {
    if (katex) drawMath(katex);
    // A library that does not load leaves the formulas as written.
    else void loadKatex().then(drawMath).catch(() => undefined);
  }
  const drawn = [...root.querySelectorAll<HTMLElement>('[data-diagram]')];
  const redraw = () => { for (const el of drawn) void drawDiagram(el, alive); };
  if (drawn.length) {
    redraw();
    if (!watching) { watching = true; watchEffectiveTheme(() => onTheme.forEach((again) => again())); }
    onTheme.add(redraw);
  }
  return () => { live = false; onTheme.delete(redraw); };
}

/** A drawn diagram as a picture of its own, in the colours it has on screen: to zoom and to select from. */
export function diagramPicture(el: HTMLElement): string | null {
  const shown = el.querySelector('.diagram-view svg');
  if (!shown) return null;
  const copy = shown.cloneNode(true) as SVGSVGElement;
  const style = getComputedStyle(shown);
  const [, , width, height] = (shown.getAttribute('viewBox') ?? '').split(/\s+/).map(Number);
  if (width && height) { copy.setAttribute('width', String(Math.ceil(width))); copy.setAttribute('height', String(Math.ceil(height))); }
  for (const name of new Set(copy.outerHTML.match(/--mermaid-[\w-]+/g) ?? [])) {
    const value = style.getPropertyValue(name).trim();
    if (value) copy.style.setProperty(name, value);
  }
  copy.style.maxWidth = 'none';
  copy.style.background = getComputedStyle(el).backgroundColor;
  return `data:image/svg+xml;charset=utf-8,${encodeURIComponent(new XMLSerializer().serializeToString(copy))}`;
}

/**
 * The words of a selection, with a drawn formula or diagram given as it was written. A selection
 * inside one diagram is its labels, as selected.
 */
export function selectedText(selection: Selection): string {
  if (!selection.rangeCount) return '';
  const range = selection.getRangeAt(0).cloneRange();
  const richAt = (node: Node) => (node.nodeType === 1 ? (node as Element) : node.parentElement)?.closest<HTMLElement>('.drawn[data-rich]') ?? null;
  const start = richAt(range.startContainer);
  const end = richAt(range.endContainer);
  if (start && start === end && start.dataset.diagram !== undefined) return selection.toString();
  if (start) range.setStartBefore(start);
  if (end) range.setEndAfter(end);
  const part = range.cloneContents();
  const rich = part.querySelectorAll<HTMLElement>('.drawn[data-rich]');
  if (!rich.length) return selection.toString();
  for (const el of rich) el.replaceChildren(el.dataset.rich ?? '');
  // Laid out off screen, so that lines break where they do in the reply.
  const holder = document.createElement('div');
  holder.className = 'md selection-copy';
  holder.append(part);
  document.body.append(holder);
  const text = holder.innerText;
  holder.remove();
  return text;
}
