// Select to agent, on the page: who gets what is selected (a context the workspace, the new chat
// screen and Jake each provide), text selected in an open file, and an area drawn on a picture.
// Every viewer uses these two; send-to-agent.ts lists which kind of file uses which.

import { createContext, type CSSProperties, type RefObject, useContext, useEffect, useLayoutEffect, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import type { Chat } from '../data/source';
import { conversationKey } from '../data/snapshot-chats';
import { COMPOSER_HANDOFF, type ComposerHandoff } from './annotate';
import { areaIn, areaName, areaQuote, cropSize, fileQuote, moveArea, rowRange, cellRange, type Area, type FilePick, type Point, type Size } from './send-to-agent';
import { selectedText } from './rich-draw';
import { layerOf, SelectionBar, SelectionToolbar, type Picked } from './SelectionToolbar';
import { toolbarPosition } from './side-chat';

export interface AgentTarget {
  /** Why the message box cannot take anything (a chat that is only watched), or null. */
  blocked: string | null;
  add: (markdown: string, files: File[]) => void;
  /** Left out where no side chat can start. */
  side?: (markdown: string, files: File[]) => void;
  notice: (message: string) => void;
}

/** Who gets a selection made in a file here. Null where there is nobody to send it to. */
export const SendToAgent = createContext<AgentTarget | null>(null);

/** Puts text and pictures in the message box that goes by `key`. False when that box is not open. */
export function putInBox(key: string, markdown: string, files: File[]): boolean {
  const detail: ComposerHandoff = { key, mode: 'quote', text: markdown, files };
  window.dispatchEvent(new CustomEvent(COMPOSER_HANDOFF, { detail }));
  return Boolean(detail.result);
}
export const putInChat = (chat: Pick<Chat, 'id' | 'conversationId'>, markdown: string, files: File[]) => putInBox(conversationKey(chat), markdown, files);

/* ---------- Text ---------- */

/** What an editor (Monaco keeps its own selection) says is selected. */
export type EditorPick = () => { text: string; from: number; to: number; rect: Picked['rect'] } | null;

const LINE = '[data-line]';
const parentElement = (node: Node | null) => (node?.nodeType === 1 ? (node as Element) : node?.parentElement ?? null);

/** The part of one line that is inside the selection, without its number. */
function lineText(line: Element, range: Range): string {
  const own = line.ownerDocument.createRange();
  own.selectNodeContents(line.querySelector('code, .diff-code') ?? line);
  if (range.compareBoundaryPoints(Range.START_TO_START, own) > 0) own.setStart(range.startContainer, range.startOffset);
  if (range.compareBoundaryPoints(Range.END_TO_END, own) < 0) own.setEnd(range.endContainer, range.endOffset);
  return own.toString();
}

/**
 * The selection inside `root` as a quote with its place in the file. Viewers mark their lines:
 * `data-line="12"`, `"old:12"` or `"new:12"` in a diff, `data-lines="3-9"` on a block of rendered
 * Markdown, `data-page="2"` on a PDF page, `data-place="slide 3"` on another part of a document and
 * `data-cell="2:7"` on the cell in column 2 of row 7.
 */
export function readFile(root: HTMLElement | null, file: { path: string; language?: string; note?: string }): Picked | null {
  const selection = root?.ownerDocument.defaultView?.getSelection();
  if (!root || !selection || selection.isCollapsed || !selection.rangeCount) return null;
  const range = selection.getRangeAt(0);
  if (!root.contains(range.commonAncestorContainer) || parentElement(selection.anchorNode)?.closest('input, textarea, .monaco-editor, .side-toolbar')) return null;
  const pick: FilePick = { path: file.path, note: file.note, text: '' };
  let lines = [...root.querySelectorAll<HTMLElement>(LINE)].filter((line) => range.intersectsNode(line));
  if (lines.length) {
    // Side by side, the browser selects across both columns; the side the selection starts on counts.
    const columns = lines[0].classList.contains('diff-sbs-cell');
    const side = (line: HTMLElement) => (line.dataset.line!.includes(':') ? line.dataset.line!.split(':')[0] : '');
    if (columns) {
      const first = parentElement(range.startContainer)?.closest<HTMLElement>('.diff-sbs-cell');
      const wanted = first?.dataset.line ? side(first) : side(lines[0]);
      lines = lines.filter((line) => side(line) === wanted);
    }
    const texts = lines.map((line) => lineText(line, range));
    // Dragging to the start of the next line does not mean that line.
    if (texts.length > 1 && !texts[texts.length - 1]) { texts.pop(); lines.pop(); }
    if (texts.length > 1 && !texts[0] && range.startOffset > 0) { texts.shift(); lines.shift(); }
    const diff = side(lines[0]) !== '';
    const counted = diff && lines.some((line) => side(line) === 'new') ? lines.filter((line) => side(line) === 'new') : lines;
    const numbers = counted.map((line) => Number(line.dataset.line!.split(':').pop()));
    pick.text = texts.map((text) => (text.trim() ? text : '')).join('\n');
    pick.from = Math.min(...numbers);
    pick.to = Math.max(...numbers);
    pick.language = diff && !columns ? 'diff' : file.language ?? '';
    if (diff && side(counted[0]) === 'old') pick.note = 'before the change';
  } else {
    pick.text = selectedText(selection);
    // The innermost blocks count: a list spans all its items, and only some are selected.
    const blocks = new Set([...root.querySelectorAll<HTMLElement>('[data-lines]')].filter((block) => range.intersectsNode(block)));
    for (const block of [...blocks]) { const outer = block.parentElement?.closest<HTMLElement>('[data-lines]'); if (outer) blocks.delete(outer); }
    if (blocks.size) {
      const spans = [...blocks].map((block) => block.dataset.lines!.split('-').map(Number));
      pick.from = Math.min(...spans.map(([from]) => from));
      pick.to = Math.max(...spans.map(([, to]) => to));
    }
    const pages = [range.startContainer, range.endContainer].map((node) => Number(parentElement(node)?.closest<HTMLElement>('[data-page]')?.dataset.page)).filter(Boolean);
    const cells = [...root.querySelectorAll<HTMLElement>('[data-cell]')].filter((cell) => range.intersectsNode(cell)).map((cell) => cell.dataset.cell!.split(':').map(Number));
    const part = parentElement(range.startContainer)?.closest<HTMLElement>('[data-place]')?.dataset;
    pick.place = [part?.place, cells.length ? (part?.kind === 'table' ? rowRange : cellRange)(cells) : ''].filter(Boolean).join(', ');
    if (pages.length) { pick.page = pages[0]; pick.toPage = pages[pages.length - 1]; }
  }
  const text = fileQuote(pick);
  const r = range.getBoundingClientRect();
  // A page inside a frame measures from the frame's own corner.
  const frame = root.ownerDocument.defaultView?.frameElement?.getBoundingClientRect();
  const box = frame ?? root.getBoundingClientRect();
  const [dx, dy] = [frame?.left ?? 0, frame?.top ?? 0];
  if (!text || (!r.width && !r.height) || r.bottom + dy <= box.top || r.top + dy >= box.bottom) return null;
  return { text, rect: { left: Math.max(r.left + dx, box.left), right: Math.min(r.right + dx, box.right), top: Math.max(r.top + dy, box.top), bottom: Math.min(r.bottom + dy, box.bottom) } };
}

/** The bar over text selected in a file. `root` holds the file's text and nothing else. */
export function FileSelection({ root, path, language, note, editor }: {
  root: RefObject<HTMLElement | null>;
  path: string;
  language?: string;
  note?: string;
  editor?: RefObject<EditorPick | null>;
}) {
  const to = useContext(SendToAgent);
  if (!to) return null;
  return (
    <SelectionToolbar
      scroller={root}
      quoteBlocked={to.blocked}
      pick={(el) => {
        const edited = editor?.current?.();
        if (edited) return { text: fileQuote({ path, language: language ?? '', note, ...edited }), rect: edited.rect };
        const page = el?.querySelector<HTMLIFrameElement>('iframe.file-page')?.contentDocument?.body;
        const inside = page ? readFile(page, { path }) : null;
        return inside ? { ...inside, clear: () => page?.ownerDocument.getSelection()?.removeAllRanges() } : readFile(el, { path, language, note });
      }}
      onQuote={(text) => to.add(text, [])}
      onSide={to.side && ((text) => to.side!(text, []))}
      onNotice={to.notice}
    />
  );
}

/* ---------- Pictures ---------- */

/** Whether a picture shown here can be selected from: someone must be there to get it. */
export function useCanSendArea(): boolean {
  const to = useContext(SendToAgent);
  return Boolean(to && (!to.blocked || to.side));
}

/**
 * Lies exactly over a shown picture and takes a drag as an area of it. With the keyboard, Enter
 * places a box, arrow keys move it, Shift and arrow keys resize it, and Enter adds it.
 */
export function AreaPicker({ path, page, place, natural, drawing = false, picture, style, autoFocus = false, onDone }: {
  path: string;
  page?: number;
  /** Where in a video the picture is. */
  place?: string;
  natural: Size;
  /** An SVG: cut out sharp at any size. */
  drawing?: boolean;
  picture: () => CanvasImageSource | null;
  style?: CSSProperties;
  autoFocus?: boolean;
  onDone: () => void;
}) {
  const to = useContext(SendToAgent);
  const [area, setArea] = useState<Area | null>(null);
  const [drawingNow, setDrawingNow] = useState(false);
  const [pos, setPos] = useState<ReturnType<typeof toolbarPosition> | null>(null);
  const from = useRef<Point | null>(null);
  const cover = useRef<HTMLDivElement>(null);
  const box = useRef<HTMLDivElement>(null);
  const bar = useRef<HTMLDivElement>(null);
  useEffect(() => { if (autoFocus) cover.current?.focus({ preventScroll: true }); }, [autoFocus]);

  // One area at a time: starting on another page of a PDF, or going back to the text, lets this one go.
  useEffect(() => {
    const away = (event: PointerEvent) => {
      const at = event.target as Element | null;
      if (!cover.current?.contains(at) && !bar.current?.contains(at) && !at?.closest?.('.img-tools')) setArea(null);
    };
    document.addEventListener('pointerdown', away);
    return () => document.removeEventListener('pointerdown', away);
  }, []);

  // The bar follows its box when the picture is zoomed, scrolled or resized under it.
  useLayoutEffect(() => {
    if (!area || drawingNow) { setPos(null); return undefined; }
    let frame = 0;
    let last = '';
    const follow = () => {
      if (box.current && bar.current) {
        const next = toolbarPosition(box.current.getBoundingClientRect(), { width: bar.current.offsetWidth, height: bar.current.offsetHeight }, { width: window.innerWidth, height: window.innerHeight });
        if (last !== `${next.left},${next.top}`) { last = `${next.left},${next.top}`; setPos(next); }
      }
      frame = requestAnimationFrame(follow);
    };
    follow();
    return () => cancelAnimationFrame(frame);
  }, [area, drawingNow]);

  if (!to) return null;

  const send = async (put: (markdown: string, files: File[]) => void) => {
    const image = picture();
    if (!area || !image) return;
    const size = cropSize(area, drawing);
    const canvas = document.createElement('canvas');
    canvas.width = size.w;
    canvas.height = size.h;
    canvas.getContext('2d')?.drawImage(image, area.x, area.y, area.w, area.h, 0, 0, size.w, size.h);
    const blob = await new Promise<Blob | null>((resolve) => { canvas.toBlob(resolve, 'image/png'); }).catch(() => null);
    if (!blob) { to.notice('Could not cut out that area. Attach the whole picture instead.'); return; }
    const name = areaName(path, Date.now().toString(36));
    onDone();
    put(areaQuote({ path, page, place, area, natural, file: name }), [new File([blob], name, { type: 'image/png' })]);
  };
  const main = to.blocked ? to.side : to.add;

  // React sends the bar's events here too, though it is drawn elsewhere: they are the bar's own.
  const fromBar = (event: React.SyntheticEvent) => {
    if (cover.current?.contains(event.target as Node)) return false;
    event.stopPropagation();
    return true;
  };
  const point = (event: React.PointerEvent): Point => ({ x: event.clientX, y: event.clientY });
  const drag = (event: React.PointerEvent) => {
    if (!from.current || !cover.current) return;
    setArea(areaIn(from.current, point(event), cover.current.getBoundingClientRect(), natural));
  };
  const onKeyDown = (event: React.KeyboardEvent) => {
    if (fromBar(event)) return;
    if (event.key === 'Escape') { if (area) setArea(null); else onDone(); }
    else if (event.key === 'Enter' && !area) setArea({ x: Math.round(natural.w / 4), y: Math.round(natural.h / 4), w: Math.max(1, Math.round(natural.w / 2)), h: Math.max(1, Math.round(natural.h / 2)) });
    else if (event.key === 'Enter' && main) void send(main);
    else if (event.key === 'Tab' && !event.shiftKey && area && bar.current) bar.current.querySelector('button')?.focus();
    else {
      const next = area && moveArea(area, event.key, event.shiftKey, natural);
      if (!next) return;
      setArea(next);
    }
    event.preventDefault();
    event.stopPropagation();
  };
  const part = (value: number, whole: number) => `${(value / whole) * 100}%`;
  return (
    <div ref={cover} className="area-cover" style={style} tabIndex={0} role="group"
      aria-label={`Select an area of ${path.split(/[\\/]/).pop()}${page ? `, page ${page}` : ''}. Drag over it, or press Enter to place a box, then use the arrow keys to move it and Shift with the arrow keys to resize it.`}
      onPointerDown={(event) => {
        if (fromBar(event) || event.button !== 0) return;
        event.stopPropagation();
        event.currentTarget.setPointerCapture(event.pointerId);
        from.current = point(event);
        setArea(null);
        setDrawingNow(true);
      }}
      onPointerMove={drag}
      onPointerUp={(event) => { drag(event); from.current = null; setDrawingNow(false); }}
      onPointerCancel={() => { from.current = null; setArea(null); setDrawingNow(false); }}
      onDoubleClick={(event) => event.stopPropagation()}
      onKeyDown={onKeyDown}>
      {area && <div ref={box} className="area-box" style={{ left: part(area.x, natural.w), top: part(area.y, natural.h), width: part(area.w, natural.w), height: part(area.h, natural.h) }} />}
      <span className="sr-only" role="status">{area && !drawingNow ? `Selected ${area.w} by ${area.h} pixels. Press Enter to ${to.blocked ? 'ask in a side chat' : 'add it to your message'}.` : ''}</span>
      {area && !drawingNow && createPortal(
        <SelectionBar bar={bar} label="Selected area" pos={pos} onEscape={() => { setArea(null); cover.current?.focus(); }} actions={[
          ...(to.side ? [{ icon: 'chats', label: 'Ask in side chat', title: 'Ask about this area in a side chat', run: () => void send(to.side!) }] : []),
          ...(to.blocked ? [] : [{ icon: 'attach', label: 'Add to message', title: 'Attach this area to your message', run: () => void send(to.add) }]),
        ]} />,
        layerOf(cover.current),
      )}
    </div>
  );
}
