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
  endLine?: number;
  quote?: string;
  baseRevision: string;
  hunkFingerprint: string;
  body: string;
  createdAt: string;
  /** Resolved comments stay listed but are left out of the next batch. */
  resolved?: boolean;
  /** When the comment last went to an agent. */
  sentAt?: string;
  /** Up to three unchanged-or-changed lines just above and below the commented lines, for re-anchoring. */
  before?: string[];
  after?: string[];
}

/** Where a saved comment sits in the current diff. */
export interface CommentAnchor {
  /** current: same lines; moved: same text at other line numbers; outdated: the text is gone; unknown: the file's diff is not loaded. */
  status: 'current' | 'moved' | 'outdated' | 'unknown';
  line: number;
  endLine?: number;
}

/** A chat that can receive a review batch. */
export interface ReviewTarget {
  id: string;
  title: string;
  agent: string;
  /** The chat whose folder the diff shows. */
  owner: boolean;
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
  // Lines each side of the current hunk still has, from its header: anything after them (a blank
  // line where two diffs were joined, say) is not part of the hunk.
  let oldLeft = Infinity;
  let newLeft = Infinity;

  for (const line of raw) {
    if (line.startsWith('@@')) {
      current = { header: line, lines: [] };
      hunks.push({ ...current, fingerprint: '' });
      const counts = /^@@ -\d+(?:,(\d+))? \+\d+(?:,(\d+))? @@/.exec(line);
      oldLeft = counts ? Number(counts[1] ?? 1) : Infinity;
      newLeft = counts ? Number(counts[2] ?? 1) : Infinity;
    } else if (current && (oldLeft > 0 || newLeft > 0) && !line.startsWith('\\ No newline')) {
      // Inside a hunk every line is content, even one that reads like a header ("--- a" removed).
      hunks[hunks.length - 1].lines.push(line);
      if (!line.startsWith('+')) oldLeft -= 1;
      if (!line.startsWith('-')) newLeft -= 1;
    }
  }

  for (const hunk of hunks) {
    hunk.fingerprint = fnv1a(`${hunk.header}\n${hunk.lines.join('\n')}`);
  }

  const rows: ParsedDiffRow[] = [];
  let hunkIndex = -1;
  let oldLine = 0;
  let newLine = 0;

  for (const line of hunks.flatMap((h) => [h.header, ...h.lines])) {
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

interface SideLine { line: number; text: string }

/** The lines one side of the diff shows (old: unchanged and removed; new: unchanged and added), in order. */
function sideLines(rows: ParsedDiffRow[], side: DiffSide): SideLine[] {
  const out: SideLine[] = [];
  for (const row of rows) {
    if (row.type === 'hunk') continue;
    const line = side === 'old' ? row.oldLine : row.newLine;
    if (line != null) out.push({ line, text: row.text });
  }
  return out;
}

const CONTEXT_LINES = 3;

/**
 * What a new comment remembers about where it sits: the commented text and up to three lines just
 * above and below it on the same side. Later diffs are searched for this text, not for line numbers.
 */
export function anchorContext(
  rows: ParsedDiffRow[],
  side: DiffSide,
  line: number,
  endLine?: number,
): { quote: string; before: string[]; after: string[] } {
  const seq = sideLines(rows, side);
  const last = endLine ?? line;
  const first = seq.findIndex((l) => l.line === line);
  const end = seq.findIndex((l) => l.line === last);
  const quote = seq.filter((l) => l.line >= line && l.line <= last).map((l) => l.text).join('\n');
  const before: string[] = [];
  for (let k = first - 1; first > 0 && k >= 0 && before.length < CONTEXT_LINES; k--) {
    if (seq[k].line !== seq[k + 1].line - 1) break;
    before.unshift(seq[k].text);
  }
  const after: string[] = [];
  for (let k = end + 1; end >= 0 && k < seq.length && after.length < CONTEXT_LINES; k++) {
    if (seq[k].line !== seq[k - 1].line + 1) break;
    after.push(seq[k].text);
  }
  return { quote, before, after };
}

/**
 * Finds a comment's lines in the current diff of its file. The commented text is matched exactly;
 * when it appears more than once, the copy whose surrounding lines match best wins, then the one
 * nearest the old line number. When the text is gone the comment is outdated: it is never moved
 * onto other code.
 */
export function reanchorComment(comment: DiffComment, rows: ParsedDiffRow[]): CommentAnchor {
  const original = { line: comment.line, endLine: comment.endLine };
  if (rows.length === 0) return { status: 'unknown', ...original };
  if (comment.quote === undefined) {
    // Comments saved before quotes were kept can only be checked by hunk and line.
    const found = rows.some((row) => row.type !== 'hunk' && row.hunkFingerprint === comment.hunkFingerprint
      && (comment.side === 'old' ? row.oldLine : row.newLine) === comment.line);
    return { status: found ? 'current' : 'outdated', ...original };
  }
  const seq = sideLines(rows, comment.side);
  const want = comment.quote.split('\n');
  const n = want.length;
  const before = comment.before ?? [];
  const after = comment.after ?? [];
  let best = -1;
  let bestScore = -1;
  let candidates = 0;
  for (let p = 0; p + n <= seq.length; p++) {
    let match = true;
    for (let k = 0; k < n && match; k++) {
      match = seq[p + k].text === want[k] && (k === 0 || seq[p + k].line === seq[p + k - 1].line + 1);
    }
    if (!match) continue;
    candidates += 1;
    let score = 0;
    for (let k = 0; k < before.length; k++) {
      const at = p - 1 - k;
      if (at < 0 || seq[at].line !== seq[p].line - 1 - k || seq[at].text !== before[before.length - 1 - k]) break;
      score += 1;
    }
    for (let k = 0; k < after.length; k++) {
      const at = p + n + k;
      if (at >= seq.length || seq[at].line !== seq[p + n - 1].line + 1 + k || seq[at].text !== after[k]) break;
      score += 1;
    }
    const nearer = best >= 0 && Math.abs(seq[p].line - comment.line) < Math.abs(seq[best].line - comment.line);
    if (score > bestScore || (score === bestScore && nearer)) {
      best = p;
      bestScore = score;
    }
  }
  if (best < 0) return { status: 'outdated', ...original };
  // A short or repeated line ("}", "return;") only counts as the same place when its neighbours agree.
  const hadContext = before.length + after.length > 0;
  const weak = candidates > 1 || comment.quote.replace(/\s+/g, '').length < 8;
  if (hadContext && bestScore === 0 && weak) return { status: 'outdated', ...original };
  const line = seq[best].line;
  const endLine = comment.endLine !== undefined ? seq[best + n - 1].line : undefined;
  return { status: line === comment.line && endLine === comment.endLine ? 'current' : 'moved', line, endLine };
}

/** Re-anchors every comment against the current diff of its own file; files without a loaded diff are unknown. */
export function anchorComments(comments: DiffComment[], rowsByFile: Map<string, ParsedDiffRow[]>): Map<string, CommentAnchor> {
  const out = new Map<string, CommentAnchor>();
  for (const comment of comments) {
    const rows = rowsByFile.get(comment.file);
    out.set(comment.id, rows ? reanchorComment(comment, rows) : { status: 'unknown', line: comment.line, endLine: comment.endLine });
  }
  return out;
}

/** The comments the next Send includes: every one not resolved. */
export function reviewBatch(comments: DiffComment[]): DiffComment[] {
  return comments.filter((comment) => !comment.resolved);
}

/** Marks one comment resolved or open again. */
export function setResolved(comments: DiffComment[], id: string, resolved: boolean): DiffComment[] {
  return comments.map((comment) => {
    if (comment.id !== id) return comment;
    const next = { ...comment };
    if (resolved) next.resolved = true;
    else delete next.resolved;
    return next;
  });
}

/** Records that these comments went to an agent at `at`. */
export function markSent(comments: DiffComment[], ids: Set<string>, at: string): DiffComment[] {
  return comments.map((comment) => (ids.has(comment.id) ? { ...comment, sentAt: at } : comment));
}

/** Counts for the review bar. */
export function reviewSummary(comments: DiffComment[], anchors: Map<string, CommentAnchor>): { open: number; resolved: number; outdated: number } {
  let open = 0;
  let resolved = 0;
  let outdated = 0;
  for (const comment of comments) {
    if (comment.resolved) resolved += 1;
    else open += 1;
    if (!comment.resolved && anchors.get(comment.id)?.status === 'outdated') outdated += 1;
  }
  return { open, resolved, outdated };
}

/** Formats a batch of review comments as one message for the agent. Lines are where each comment sits now. */
export function formatReviewFeedback(
  comments: DiffComment[],
  anchors: Map<string, CommentAnchor>,
  options: { fromChat?: string } = {},
): string {
  if (comments.length === 0) return '';
  const lines = comments.map((c) => {
    const anchor = anchors.get(c.id);
    const outdated = anchor?.status === 'outdated';
    const line = outdated || !anchor ? c.line : anchor.line;
    const endLine = outdated || !anchor ? c.endLine : anchor.endLine;
    const tags = [
      outdated ? '[outdated: these lines changed after the comment; the quote is the original code]' : '',
      c.sentAt ? '[sent before, still open]' : '',
    ].filter(Boolean).join(' ');
    const quote = c.quote !== undefined ? `\n${c.quote.split('\n').map((text) => `  > ${text}`).join('\n')}` : '';
    return `- \`${c.file}\` (${c.side}:${line}${endLine ? `-${endLine}` : ''})${tags ? ' ' + tags : ''}: ${c.body}${quote}`;
  });
  const from = options.fromChat ? `\nThese comments are about the changes in the chat "${options.fromChat}".` : '';
  return `Diff review comments:${from}\n${lines.join('\n')}`;
}

/** A chat in the review's project that can take the batch; only the fields this needs. */
export interface TargetCandidate {
  id: string;
  title: string;
  agent: string;
  project: string;
  archived?: boolean;
  /** False for chats Noyce only watches: it cannot send to them. */
  managed?: boolean;
  lastAt?: string;
}

/**
 * Who can receive a review batch: the chat that owns the diff first, then other chats in the same
 * project that Noyce can send to, most recent first. A chat Noyce only watches (it runs in another
 * app) cannot take messages, so it is left out and its review goes to one of the others; with none,
 * the list is empty and the review can start a new chat instead.
 */
export function reviewTargets(chats: TargetCandidate[] | null | undefined, owner: TargetCandidate, limit = 8): ReviewTarget[] {
  const seen = new Set([owner.id]);
  const others: TargetCandidate[] = [];
  for (const chat of chats ?? []) {
    if (seen.has(chat.id) || chat.project !== owner.project || chat.archived || chat.managed === false) continue;
    seen.add(chat.id);
    others.push(chat);
  }
  others.sort((a, b) => (b.lastAt ?? '').localeCompare(a.lastAt ?? ''));
  return [
    ...(owner.managed === false ? [] : [{ id: owner.id, title: owner.title, agent: owner.agent, owner: true }]),
    ...others.slice(0, limit).map((chat) => ({ id: chat.id, title: chat.title, agent: chat.agent, owner: false })),
  ];
}
