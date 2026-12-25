// Select to agent: select text in any file Noyce shows, or draw a box on a picture, and put it in
// the chat's message box or a side chat. The wording and the arithmetic live here, free of React;
// SendToAgent.tsx draws it and FileContents.tsx shows the files.

import { quoteMarkdown } from './side-chat';

/** How each kind of file is selected from: its text, or also an area of its picture. */
export const SELECTS = {
  text: 'text',
  code: 'text',
  json: 'text',
  csv: 'text',
  markdown: 'text',
  html: 'text',
  other: 'text',
  // As a picture, or the words in it.
  image: 'both',
  svg: 'both',
  pdf: 'both',
  // Pictures inside it open in the picture viewer, which selects areas.
  document: 'text',
  // One frame is a picture; what is said and what changes is text.
  video: 'both',
  audio: 'text',
  // What kind of file it is, or the list of files in it.
  binary: 'text',
} as const satisfies Record<string, 'text' | 'both'>;
export type FileKind = keyof typeof SELECTS;

const span = (text: string) => (text.includes('`') ? `\`\`${text}\`\`` : `\`${text}\``);
const range = (one: string, many: string, from?: number, to = from) => (from == null ? '' : from === to ? `, ${one} ${from}` : `, ${many} ${from} to ${to}`);

export interface FilePick {
  path: string;
  text: string;
  /** Set for code, which is quoted exactly in a fence. Without it the text is quoted as words. */
  language?: string;
  from?: number;
  to?: number;
  page?: number;
  toPage?: number;
  /** Where else in the file it is, such as "slide 3" or "sheet Costs, cells A1 to B4". */
  place?: string;
  /** Said after the lines, such as "before the change". */
  note?: string;
}

/** Selected text of a file as Markdown: where it is from, then the text. Empty for only spaces. */
export function fileQuote({ path, text, language, from, to, page, toPage, place, note }: FilePick): string {
  if (!text.trim()) return '';
  const head = `${span(path)}${range('page', 'pages', page, toPage)}${range('line', 'lines', from, to)}${place ? `, ${place}` : ''}${note ? ` (${note})` : ''}:\n\n`;
  if (language === undefined) return head + quoteMarkdown(text);
  const fence = '`'.repeat(Math.max(3, ...(text.match(/`+/g) ?? []).map((run) => run.length + 1)));
  return `${head}${fence}${language}\n${text.replace(/\r\n?/g, '\n').replace(/\n+$/, '')}\n${fence}\n\n`;
}

/** The letters of a spreadsheet column, from 1: 1 is A, 28 is AB. */
export function columnName(column: number): string {
  return column > 0 ? columnName(Math.floor((column - 1) / 26)) + String.fromCharCode(65 + ((column - 1) % 26)) : '';
}

/** The cells between the corners of a selection: "cell B2" or "cells A1 to C4". `cells` are [column, row]. */
export function cellRange(cells: number[][]): string {
  const [columns, rows] = [0, 1].map((side) => cells.map((cell) => cell[side]));
  const [from, to] = [Math.min, Math.max].map((end) => `${columnName(end(...columns))}${end(...rows)}`);
  return from === to ? `cell ${from}` : `cells ${from} to ${to}`;
}

/** The rows of a database table a selection covers: "rows 2 to 5". */
export const rowRange = (cells: number[][]): string => range('row', 'rows', Math.min(...cells.map((cell) => cell[1])), Math.max(...cells.map((cell) => cell[1]))).slice(2);

export type Point = { x: number; y: number };
/** A box in the picture's own pixels. */
export type Area = Point & { w: number; h: number };
export type Size = { w: number; h: number };

const clamp = (value: number, low: number, high: number) => Math.min(high, Math.max(low, value));

/** The pixels of the picture under a drag on the screen, or null for a click. */
export function areaIn(a: Point, b: Point, shown: { left: number; top: number; width: number; height: number }, natural: Size): Area | null {
  if (Math.abs(a.x - b.x) < 4 && Math.abs(a.y - b.y) < 4) return null;
  const x = (p: Point) => clamp(Math.round(((p.x - shown.left) / shown.width) * natural.w), 0, natural.w);
  const y = (p: Point) => clamp(Math.round(((p.y - shown.top) / shown.height) * natural.h), 0, natural.h);
  const left = Math.min(x(a), x(b));
  const top = Math.min(y(a), y(b));
  const w = Math.abs(x(a) - x(b));
  const h = Math.abs(y(a) - y(b));
  return w && h ? { x: left, y: top, w, h } : null;
}

/** An arrow key moves the area by a fiftieth of the picture; with `resize` it moves its far corner. */
export function moveArea(area: Area, key: string, resize: boolean, natural: Size): Area | null {
  const step = Math.max(1, Math.round(Math.max(natural.w, natural.h) / 50));
  const by = ({ ArrowLeft: [-step, 0], ArrowRight: [step, 0], ArrowUp: [0, -step], ArrowDown: [0, step] } as Record<string, [number, number]>)[key];
  if (!by) return null;
  const least = (side: number) => Math.min(step, side);
  return resize
    ? { ...area, w: clamp(area.w + by[0], least(area.w), natural.w - area.x), h: clamp(area.h + by[1], least(area.h), natural.h - area.y) }
    : { ...area, x: clamp(area.x + by[0], 0, natural.w - area.w), y: clamp(area.y + by[1], 0, natural.h - area.h) };
}

/** A file's name as the person knows it: without the id Noyce saves an attachment under. */
export const shownName = (path: string) => {
  const name = path.split(/[\\/]/).pop() || path;
  return /[\\/]attachments[\\/]/.test(path) ? name.replace(/^[0-9a-f]{12}-(?=.)/, '') : name;
};

/** The cut-out's file name: the picture's name without the id Noyce saves attachments under, and a stamp so two never clash. */
export function areaName(path: string, stamp: string): string {
  const base = (path.split(/[\\/]/).pop() || 'picture').replace(/^[0-9a-f]{12}-/, '').replace(/\.[^.]+$/, '') || 'picture';
  return `${base}-area-${stamp}.png`;
}

/** Says which part of which picture is attached. */
export function areaQuote({ path, page, place, area, natural, file }: { path: string; page?: number; /** Where in a video, such as "the frame at 0:01.25". */ place?: string; area: Area; natural: Size; file: string }): string {
  const where = page
    ? `page ${page} of ${span(path)}`
    : `${place ? `${place} of ` : ''}${span(path)} (from ${area.x}, ${area.y} to ${area.x + area.w}, ${area.y + area.h} of ${natural.w} x ${natural.h} pixels)`;
  return `Part of ${where}, attached as ${span(file)}:\n\n`;
}

/** Says which frame of which video is attached. */
export const frameQuote = (path: string, at: number, file: string): string => `The frame at ${clock(at)} of ${span(path)}, attached as ${span(file)}:\n\n`;

/** A moment in a video as the sheets and the agent's text write it: 1250 is 0:01.25. */
export function clock(ms: number): string {
  const [hours, minutes] = [Math.floor(ms / 3600000), Math.floor(ms / 60000) % 60];
  const seconds = String(Math.floor(ms / 1000) % 60).padStart(2, '0');
  const rest = String(ms % 1000).padStart(3, '0').replace(/0$/, '');
  return `${hours ? `${hours}:${String(minutes).padStart(2, '0')}` : minutes}:${seconds}.${rest}`;
}

const MOST = 2048;
const DRAWING = 1024;
/** The size a cut-out is saved at: never larger than agents use, and a drawing (SVG) sharp enough to read. */
export function cropSize(area: Area, drawing: boolean): Size {
  const long = Math.max(area.w, area.h);
  const scale = drawing ? Math.max(1, DRAWING / long) : 1;
  const fit = Math.min(scale, MOST / long);
  return { w: Math.max(1, Math.round(area.w * fit)), h: Math.max(1, Math.round(area.h * fit)) };
}
