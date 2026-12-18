import { chatMatches } from '../data/snapshot-chats';
// Cross-worktree conflict prediction, as the desktop reports it (Rust does the git work).
// These helpers only shape that report for display.

export interface ConflictFile { path: string; kind: string }
export interface Collision { with: 'base' | 'worktree'; session_id?: string | null; branch: string; files: ConflictFile[]; hint: string }
export interface Explained { what: string; why: string; recovery: string }
export interface ConflictEntry {
  session_id: string;
  branch: string;
  base_branch: string;
  uncommitted: 'included' | 'none' | 'not_included';
  uncommitted_note?: string | null;
  status: 'clean' | 'conflicts' | 'error';
  conflict_files: number;
  collisions: Collision[];
  error?: Explained | null;
}

/** The entries of a `conflicts` reply, ignoring anything malformed. */
export function entriesOf(reply: Record<string, unknown> | null | undefined): ConflictEntry[] {
  const items = (reply?.report as { items?: unknown } | undefined)?.items;
  if (!Array.isArray(items)) return [];
  return items.filter((e): e is ConflictEntry => Boolean(e) && typeof (e as ConflictEntry).session_id === 'string' && Array.isArray((e as ConflictEntry).collisions));
}

/** The entry for a chat, whose id may be the session id or the id Noyce gave its host. */
export function entryForChat(items: ConflictEntry[], chat: Parameters<typeof chatMatches>[0]): ConflictEntry | null {
  return items.find((e) => chatMatches(chat, e.session_id)) ?? null;
}

/** Entries with conflicts, by session id, for badges in lists. */
export function conflictIndex(items: ConflictEntry[]): Map<string, ConflictEntry> {
  return new Map(items.filter((e) => e.status === 'conflicts').map((e) => [e.session_id, e]));
}

export function badgeLabel(entry: ConflictEntry): string {
  return `${entry.conflict_files} ${entry.conflict_files === 1 ? 'conflict' : 'conflicts'}`;
}

/** One sentence for tooltips and screen readers. */
export function badgeTitle(entry: ConflictEntry): string {
  const others = entry.collisions.map((c) => (c.with === 'base' ? entry.base_branch : c.branch));
  return `${badgeLabel(entry)} predicted with ${[...new Set(others)].join(', ')}. Nothing has been merged.`;
}

export interface FileOverlap { path: string; kind: string; with: Collision[] }

/** Files grouped across collisions: each file once, with everything it collides with. */
export function overlapsOf(entry: ConflictEntry): FileOverlap[] {
  const byPath = new Map<string, FileOverlap>();
  for (const c of entry.collisions) {
    for (const f of c.files) {
      const row = byPath.get(f.path) ?? { path: f.path, kind: f.kind, with: [] };
      row.with.push(c);
      byPath.set(f.path, row);
    }
  }
  return [...byPath.values()].sort((a, b) => a.path.localeCompare(b.path));
}

const KINDS: Record<string, string> = {
  content: 'Both changed the same lines',
  'add/add': 'Both added this file',
  'modify/delete': 'One changed it, the other deleted it',
  rename: 'Renamed differently',
};

export function describeKind(kind: string): string {
  return KINDS[kind] ?? 'Cannot merge cleanly';
}

export function collisionName(c: Collision, entry: ConflictEntry): string {
  return c.with === 'base' ? `${entry.base_branch} (base)` : c.branch;
}
