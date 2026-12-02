export type DiffSide = 'old' | 'new';

export interface ParsedDiffRow {
  type: 'hunk' | 'ctx' | 'add' | 'del';
  oldLine: number | null;
  newLine: number | null;
  text: string;
  hunkHeader: string;
  hunkFingerprint: string;
}

export interface SideBySideCell {
  line: number | null;
  text: string;
  kind: 'ctx' | 'add' | 'del';
  hunkFingerprint: string;
}

export interface SideBySideRow {
  hunk?: ParsedDiffRow;
  left: SideBySideCell | null;
  right: SideBySideCell | null;
}

export interface DiffComment {
  id: string;
  file: string;
  side: DiffSide;
  line: number;
  baseRevision: string;
  hunkFingerprint: string;
  body: string;
  createdAt: string;
}

function fnv1a(text: string): string {
  let hash = 0x811c9dc5;
  for (let i = 0; i < text.length; i++) {
    hash ^= text.charCodeAt(i);
    hash = Math.imul(hash, 0x01000193);
  }
  return (hash >>> 0).toString(16).padStart(8, '0');
}

export function patchRevision(patch: string): string {
  return fnv1a(patch);
}

/** Parses a unified diff patch into line-anchored rows with deterministic hunk fingerprints. */
export function parseUnifiedPatch(patch: string): ParsedDiffRow[] {
  const raw = patch.replace(/\r\n/g, '\n').replace(/\n$/, '').split('\n');
  const hunks: { header: string; lines: string[]; fingerprint: string }[] = [];
  let current: { header: string; lines: string[] } | null = null;

  for (const line of raw) {
    if (line.startsWith('@@')) {
      current = { header: line, lines: [] };
      hunks.push({ ...current, fingerprint: '' });
    } else if (
      line.startsWith('diff --git ')
      || line.startsWith('index ')
      || line.startsWith('--- ')
      || line.startsWith('+++ ')
      || line.startsWith('rename ')
      || line.startsWith('similarity ')
      || line.startsWith('new file ')
      || line.startsWith('deleted file ')
      || line.startsWith('\\ No newline')
    ) {
      continue;
    } else if (current) {
      hunks[hunks.length - 1].lines.push(line);
    }
  }

  for (const hunk of hunks) {
    hunk.fingerprint = fnv1a(`${hunk.header}\n${hunk.lines.join('\n')}`);
  }

  const rows: ParsedDiffRow[] = [];
  let hunkIndex = -1;
  let oldLine = 0;
  let newLine = 0;

  for (const line of raw) {
    if (line.startsWith('@@')) {
      hunkIndex += 1;
      const match = /^@@ -(\d+)(?:,\d+)? \+(\d+)(?:,\d+)? @@/.exec(line);
      oldLine = match ? Number(match[1]) : 1;
      newLine = match ? Number(match[2]) : 1;
      rows.push({
        type: 'hunk',
        oldLine: null,
        newLine: null,
        text: line,
        hunkHeader: line,
        hunkFingerprint: hunks[hunkIndex]?.fingerprint || fnv1a(line),
      });
      continue;
    }
    if (
      hunkIndex < 0
      || line.startsWith('diff --git ')
      || line.startsWith('index ')
      || line.startsWith('--- ')
      || line.startsWith('+++ ')
      || line.startsWith('rename ')
      || line.startsWith('similarity ')
      || line.startsWith('new file ')
      || line.startsWith('deleted file ')
      || line.startsWith('\\ No newline')
    ) {
      continue;
    }
    const hunk = hunks[hunkIndex];
    if (line.startsWith('+')) {
      rows.push({
        type: 'add',
        oldLine: null,
        newLine,
        text: line.slice(1),
        hunkHeader: hunk.header,
        hunkFingerprint: hunk.fingerprint,
      });
      newLine += 1;
    } else if (line.startsWith('-')) {
      rows.push({
        type: 'del',
        oldLine,
        newLine: null,
        text: line.slice(1),
        hunkHeader: hunk.header,
        hunkFingerprint: hunk.fingerprint,
      });
      oldLine += 1;
    } else {
      rows.push({
        type: 'ctx',
        oldLine,
        newLine,
        text: line.startsWith(' ') ? line.slice(1) : line,
        hunkHeader: hunk.header,
        hunkFingerprint: hunk.fingerprint,
      });
      oldLine += 1;
      newLine += 1;
    }
  }

  return rows;
}

/** Aligns parsed unified diff rows into paired side-by-side rows. */
export function buildSideBySideRows(rows: ParsedDiffRow[]): SideBySideRow[] {
  const out: SideBySideRow[] = [];
  let i = 0;
  while (i < rows.length) {
    const row = rows[i];
    if (row.type === 'hunk') {
      out.push({ hunk: row, left: null, right: null });
      i += 1;
      continue;
    }
    if (row.type === 'ctx') {
      out.push({
        left: { line: row.oldLine, text: row.text, kind: 'ctx', hunkFingerprint: row.hunkFingerprint },
        right: { line: row.newLine, text: row.text, kind: 'ctx', hunkFingerprint: row.hunkFingerprint },
      });
      i += 1;
      continue;
    }
    const dels: ParsedDiffRow[] = [];
    const adds: ParsedDiffRow[] = [];
    while (i < rows.length && rows[i].type === 'del') {
      dels.push(rows[i]);
      i += 1;
    }
    while (i < rows.length && rows[i].type === 'add') {
      adds.push(rows[i]);
      i += 1;
    }
    const count = Math.max(dels.length, adds.length);
    for (let k = 0; k < count; k++) {
      const del = dels[k];
      const add = adds[k];
      out.push({
        left: del ? { line: del.oldLine, text: del.text, kind: 'del', hunkFingerprint: del.hunkFingerprint } : null,
        right: add ? { line: add.newLine, text: add.text, kind: 'add', hunkFingerprint: add.hunkFingerprint } : null,
      });
    }
  }
  return out;
}

/** True when the comment's base revision or hunk/line anchor no longer matches the diff. */
export function isCommentStale(
  comment: DiffComment,
  rows: ParsedDiffRow[],
  currentBaseRevision: string,
): boolean {
  if (comment.baseRevision !== currentBaseRevision) return true;
  return !rows.some((row) => {
    if (row.type === 'hunk' || row.hunkFingerprint !== comment.hunkFingerprint) return false;
    return comment.side === 'old' ? row.oldLine === comment.line : row.newLine === comment.line;
  });
}

/** Formats diff review comments into structured markdown feedback for explicit agent send. */
export function formatReviewFeedback(comments: DiffComment[], staleIds: Set<string>): string {
  if (comments.length === 0) return '';
  const lines = comments.map((c) => {
    const staleTag = staleIds.has(c.id) ? ' [stale]' : '';
    return `- \`${c.file}\` (${c.side}:${c.line})${staleTag}: ${c.body}`;
  });
  return `Diff review comments:\n${lines.join('\n')}`;
}

export function loadDiffComments(storageKey: string): DiffComment[] {
  try {
    const raw = JSON.parse(localStorage.getItem(storageKey) || '[]');
    return Array.isArray(raw) ? raw : [];
  } catch {
    return [];
  }
}

export function saveDiffComments(storageKey: string, comments: DiffComment[]): void {
  try {
    if (comments.length === 0) localStorage.removeItem(storageKey);
    else localStorage.setItem(storageKey, JSON.stringify(comments));
  } catch {
    // Ignore storage unavailability; in-memory comments remain active.
  }
}
