// Pure view logic for the diff pane: which lines show, which unchanged regions fold away,
// where each change starts (for Next change / Previous change), and the whitespace-blind view.
// Kept free of React and the DOM so it is unit tested in web/test/diff-nav.test.mjs.
import type { ParsedDiffRow } from './diff-review';

/** Unchanged lines kept beside a change when the rest of an unchanged region folds away. */
export const FOLD_CONTEXT = 3;

/** A folded run of unchanged lines. */
export interface FoldItem {
  kind: 'fold';
  /** Stable id: "n" plus the first hidden line number in the new file, the same before and after the whole file loads. */
  key: string;
  /** How many lines are hidden, or null when it is not known yet (the end of the file). */
  count: number | null;
  /** True when the hidden lines are already here; false when the whole file must be loaded first. */
  loaded: boolean;
  /** First hidden line in the new file. */
  newStart: number;
  /** The hunk header that follows this gap, kept so its function name still shows. */
  header?: string;
}

export interface HunkItem { kind: 'hunk'; text: string }
export interface LineItem { kind: 'line'; row: ParsedDiffRow }
export interface PairItem { kind: 'pair'; left: ParsedDiffRow | null; right: ParsedDiffRow | null }
export type InlineItem = HunkItem | LineItem | FoldItem;
export type SplitItem = HunkItem | PairItem | FoldItem;
export type DiffItem = InlineItem | SplitItem;

export interface BuildOptions {
  /** Fold long unchanged regions (Hide unchanged lines). */
  collapse: boolean;
  /** The rows come from a whole-file diff, so there are no gaps between hunks. */
  full: boolean;
  /** Fold keys the reader opened. */
  expanded: ReadonlySet<string>;
  context?: number;
}

const HUNK = /^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@/;

function hunkRange(text: string): { oldStart: number; oldCount: number; newStart: number; newCount: number } | null {
  const m = HUNK.exec(text);
  if (!m) return null;
  return {
    oldStart: Number(m[1]),
    oldCount: m[2] === undefined ? 1 : Number(m[2]),
    newStart: Number(m[3]),
    newCount: m[4] === undefined ? 1 : Number(m[4]),
  };
}

/**
 * Lays parsed rows out for the inline view. A diff with the usual three lines of context gets a
 * fold for every gap between hunks (those lines are not loaded yet). A whole-file diff gets a fold
 * for every long unchanged run, keeping `context` lines next to each change.
 */
export function buildDiffItems(rows: ParsedDiffRow[], options: BuildOptions): InlineItem[] {
  const { collapse, full, expanded } = options;
  const context = options.context ?? FOLD_CONTEXT;
  const hunks: { header: ParsedDiffRow; lines: ParsedDiffRow[] }[] = [];
  for (const row of rows) {
    if (row.type === 'hunk') hunks.push({ header: row, lines: [] });
    else hunks[hunks.length - 1]?.lines.push(row);
  }
  const out: InlineItem[] = [];
  const pushLines = (lines: ParsedDiffRow[]) => {
    // Next to a gap the hunk's own context stays; at the edge of a whole file nothing needs keeping.
    const edgeKeep = full ? 0 : Number.POSITIVE_INFINITY;
    let i = 0;
    while (i < lines.length) {
      if (lines[i].type !== 'ctx') {
        out.push({ kind: 'line', row: lines[i] });
        i += 1;
        continue;
      }
      let j = i;
      while (j < lines.length && lines[j].type === 'ctx') j += 1;
      const keepHead = i > 0 ? context : edgeKeep;
      const keepTail = j < lines.length ? context : edgeKeep;
      const hidden = j - i - keepHead - keepTail;
      const start = i + keepHead;
      const key = hidden >= 2 ? 'n' + (lines[start].newLine ?? lines[start].oldLine ?? start) : '';
      if (collapse && hidden >= 2 && !expanded.has(key)) {
        for (let k = i; k < start; k++) out.push({ kind: 'line', row: lines[k] });
        out.push({ kind: 'fold', key, count: hidden, loaded: true, newStart: lines[start].newLine ?? 0 });
        for (let k = start + hidden; k < j; k++) out.push({ kind: 'line', row: lines[k] });
      } else {
        for (let k = i; k < j; k++) out.push({ kind: 'line', row: lines[k] });
      }
      i = j;
    }
  };
  let prevNewEnd = 0;
  let newFile = false;
  hunks.forEach((hunk, index) => {
    const range = hunkRange(hunk.header.text);
    if (index === 0 && range && range.oldStart === 0 && range.oldCount === 0) newFile = true;
    const deletedSide = !range || range.newCount === 0;
    const gap = full || deletedSide ? 0 : range.newStart - prevNewEnd - 1;
    if (gap > 0) {
      out.push({ kind: 'fold', key: 'n' + (prevNewEnd + 1), count: gap, loaded: false, newStart: prevNewEnd + 1, header: hunk.header.text });
    } else if (!full) {
      out.push({ kind: 'hunk', text: hunk.header.text });
    }
    pushLines(hunk.lines);
    if (range && range.newCount > 0) prevNewEnd = range.newStart + range.newCount - 1;
  });
  // Lines after the last hunk: their number is unknown until the whole file loads. Git prints
  // `context` unchanged lines after the last change unless the file ends first, so fewer means
  // the file ends there and nothing is hidden.
  const last = hunks[hunks.length - 1]?.lines ?? [];
  let trailing = 0;
  while (trailing < last.length && last[last.length - 1 - trailing].type === 'ctx') trailing += 1;
  if (!full && hunks.length > 0 && !newFile && prevNewEnd > 0 && trailing >= context) {
    out.push({ kind: 'fold', key: 'n' + (prevNewEnd + 1), count: null, loaded: false, newStart: prevNewEnd + 1 });
  }
  return out;
}

/** Pairs deleted and added lines side by side; folds and hunk headers pass through. */
export function toSplitItems(items: InlineItem[]): SplitItem[] {
  const out: SplitItem[] = [];
  let i = 0;
  while (i < items.length) {
    const item = items[i];
    if (item.kind !== 'line') {
      out.push(item);
      i += 1;
      continue;
    }
    if (item.row.type === 'ctx') {
      out.push({ kind: 'pair', left: item.row, right: item.row });
      i += 1;
      continue;
    }
    const dels: ParsedDiffRow[] = [];
    const adds: ParsedDiffRow[] = [];
    while (i < items.length) {
      const next = items[i];
      if (next.kind !== 'line' || next.row.type === 'ctx' || next.row.type === 'hunk') break;
      // A deletion after additions starts a new pair group, as git prints them.
      if (next.row.type === 'del' && adds.length > 0) break;
      (next.row.type === 'del' ? dels : adds).push(next.row);
      i += 1;
    }
    for (let k = 0; k < Math.max(dels.length, adds.length); k++) {
      out.push({ kind: 'pair', left: dels[k] ?? null, right: adds[k] ?? null });
    }
  }
  return out;
}

function isChangeItem(item: DiffItem | undefined): boolean {
  if (!item) return false;
  if (item.kind === 'line') return item.row.type === 'add' || item.row.type === 'del';
  if (item.kind === 'pair') return item.left?.type === 'del' || item.right?.type === 'add';
  return false;
}

/** Indices of the items where each change (a run of added or removed lines) starts. */
export function changeStarts(items: DiffItem[]): number[] {
  const starts: number[] = [];
  for (let i = 0; i < items.length; i++) {
    if (isChangeItem(items[i]) && !isChangeItem(items[i - 1])) starts.push(i);
  }
  return starts;
}

/** Counts changes in parsed rows, the same way changeStarts does for laid-out items. */
export function countChanges(rows: ParsedDiffRow[]): number {
  let count = 0;
  for (let i = 0; i < rows.length; i++) {
    const changed = rows[i].type === 'add' || rows[i].type === 'del';
    const before = i > 0 && (rows[i - 1].type === 'add' || rows[i - 1].type === 'del');
    if (changed && !before) count += 1;
  }
  return count;
}

/** The change Next (1) or Previous (-1) goes to from `current` (-1 when none is current yet); null at either end. */
export function stepChange(count: number, current: number, direction: 1 | -1): number | null {
  if (count <= 0) return null;
  if (current < 0) return direction === 1 ? 0 : null;
  const next = Math.min(current, count - 1) + direction;
  return next < 0 || next >= count ? null : next;
}

/**
 * The last change whose top is at or above `y`, or -1 when none is. `topOf(i)` gives change i's
 * top; tops ascend, so this reads only about log2(count) of them (each read may cost a layout).
 */
export function changeAtOffset(count: number, topOf: (index: number) => number, y: number): number {
  let lo = 0;
  let hi = count - 1;
  let found = -1;
  while (lo <= hi) {
    const mid = (lo + hi) >> 1;
    if (topOf(mid) <= y) {
      found = mid;
      lo = mid + 1;
    } else {
      hi = mid - 1;
    }
  }
  return found;
}

const squash = (text: string) => text.replace(/\s+/g, '');
const LCS_LIMIT = 4_000_000;

/** Pairs of (deleted index, added index) whose text matches once whitespace is ignored, in order. */
function matchIgnoringWhitespace(dels: string[], adds: string[]): [number, number][] {
  const a = dels.map(squash);
  const b = adds.map(squash);
  if (a.length * b.length > LCS_LIMIT) {
    // Too big for a full alignment: match lines in order, which still catches re-indented blocks.
    const pairs: [number, number][] = [];
    let j = 0;
    for (let i = 0; i < a.length && j < b.length; i++) {
      const k = b.indexOf(a[i], j);
      if (k >= 0) {
        pairs.push([i, k]);
        j = k + 1;
      }
    }
    return pairs;
  }
  const n = a.length;
  const m = b.length;
  const table = Array.from({ length: n + 1 }, () => new Uint32Array(m + 1));
  for (let i = n - 1; i >= 0; i--) {
    for (let j = m - 1; j >= 0; j--) {
      table[i][j] = a[i] === b[j] ? table[i + 1][j + 1] + 1 : Math.max(table[i + 1][j], table[i][j + 1]);
    }
  }
  const pairs: [number, number][] = [];
  let i = 0;
  let j = 0;
  while (i < n && j < m) {
    if (a[i] === b[j]) {
      pairs.push([i, j]);
      i += 1;
      j += 1;
    } else if (table[i + 1][j] >= table[i][j + 1]) {
      i += 1;
    } else {
      j += 1;
    }
  }
  return pairs;
}

/**
 * The diff as `git diff -w` would show it: a removed line and an added line that differ only in
 * whitespace become one unchanged line (showing the new text). Hunks left with no change drop out,
 * so the gap around them folds like any other unchanged region.
 */
export function ignoreWhitespace(rows: ParsedDiffRow[]): ParsedDiffRow[] {
  const out: ParsedDiffRow[] = [];
  let hunkStart = -1;
  let hunkChanged = false;
  const closeHunk = () => {
    if (hunkStart >= 0 && !hunkChanged) out.length = hunkStart;
  };
  let i = 0;
  while (i < rows.length) {
    const row = rows[i];
    if (row.type === 'hunk') {
      closeHunk();
      hunkStart = out.length;
      hunkChanged = false;
      out.push(row);
      i += 1;
      continue;
    }
    if (row.type === 'ctx') {
      out.push(row);
      i += 1;
      continue;
    }
    const dels: ParsedDiffRow[] = [];
    const adds: ParsedDiffRow[] = [];
    while (i < rows.length && (rows[i].type === 'del' || rows[i].type === 'add')) {
      (rows[i].type === 'del' ? dels : adds).push(rows[i]);
      i += 1;
    }
    const pairs = matchIgnoringWhitespace(dels.map((r) => r.text), adds.map((r) => r.text));
    let di = 0;
    let ai = 0;
    const flush = (toDel: number, toAdd: number) => {
      for (; di < toDel; di++) { out.push(dels[di]); hunkChanged = true; }
      for (; ai < toAdd; ai++) { out.push(adds[ai]); hunkChanged = true; }
    };
    for (const [d, a] of pairs) {
      flush(d, a);
      out.push({ ...adds[a], type: 'ctx', oldLine: dels[d].oldLine });
      di = d + 1;
      ai = a + 1;
    }
    flush(dels.length, adds.length);
  }
  closeHunk();
  return out;
}

/**
 * The hunks of one file out of a `git diff` reply that may hold several files: the section whose
 * header names `file` (or the only section), from its first hunk on. Empty when there is none.
 */
export function extractFilePatch(diff: string, file: string): string {
  const text = diff.replace(/\r\n/g, '\n');
  const sections = text.split(/^(?=diff --git )/m).filter((part) => part.trim());
  const named = sections.find((part) => {
    const head = part.split('\n', 1)[0];
    return head.endsWith(' b/' + file) || part.includes('\n+++ b/' + file + '\n');
  });
  const section = named ?? (sections.length === 1 ? sections[0] : '');
  const at = section.search(/^@@ /m);
  return at < 0 ? '' : section.slice(at);
}
