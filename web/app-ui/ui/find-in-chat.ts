// Finding text in one chat: where the words stand in the drawn messages, and which hit comes next.
// The computer counts the hits of the whole chat (crates/core/src/find.rs); this file marks the
// same places on screen, so both fold text the same way.

/** What the computer found: `messages` are those with hits around the place asked about. */
export interface Found {
  /** Every hit in the whole chat. */
  total: number;
  /** Hits before the first message listed. */
  skipped: number;
  /** Event id and how many hits it has, in the order of the chat. */
  messages: [string, number][];
  /** The place in `messages` of the first one at or after the place asked about. */
  next: number;
  /** Older history is still being read in, so more may turn up. */
  reading?: boolean;
}

/** One hit: the message it is in, and which hit in that message. */
export interface Hit { id: string; nth: number }

/** The number of a hit, counted from 1 over the whole chat; null when it is not in the list. */
export function numberOf(found: Found, hit: Hit | null): number | null {
  let before = found.skipped;
  for (const [id, count] of found.messages) {
    if (hit && id === hit.id) return before + Math.min(hit.nth, count - 1) + 1;
    before += count;
  }
  return null;
}

/** Where to look first: the first hit from the place asked about on, else the last one before it. */
export function firstHit(found: Found): Hit | null {
  const after = found.messages[found.next];
  if (after) return { id: after[0], nth: 0 };
  const before = found.messages.at(-1);
  return before ? { id: before[0], nth: before[1] - 1 } : null;
}

/** The same hit after the chat changed, or the one that took its place. */
export function keptHit(found: Found, hit: Hit): Hit | null {
  const same = found.messages.find(([id]) => id === hit.id);
  return same ? { id: hit.id, nth: Math.min(hit.nth, same[1] - 1) } : firstHit(found);
}

/**
 * The hit one step on (`1`) or back (`-1`). Past the listed messages it says where to look
 * again: `on` from this message, or from the other end of the chat once every hit was passed.
 */
export function step(found: Found, hit: Hit, by: 1 | -1): Hit | 'on' | 'start' | 'end' {
  const at = found.messages.findIndex(([id]) => id === hit.id);
  if (at < 0) return 'on';
  const nth = hit.nth + by;
  if (nth >= 0 && nth < found.messages[at][1]) return { id: hit.id, nth };
  const next = found.messages[at + by];
  if (next) return { id: next[0], nth: by > 0 ? 0 : next[1] - 1 };
  const listed = found.messages.reduce((sum, [, count]) => sum + count, 0);
  if (by > 0) return found.skipped + listed < found.total ? 'on' : 'start';
  return found.skipped > 0 ? 'on' : 'end';
}

/** Stands between two pieces of text drawn apart, so no words match across. */
export const APART = '\0';

interface Folded { text: string; /** For each character: its piece, and where it starts and ends there. */ piece: number[]; start: number[]; end: number[] }

/** Lower case with every run of white space as one space, remembering where each character was. */
function fold(pieces: string[]): Folded {
  const out: Folded = { text: '', piece: [], start: [], end: [] };
  const parts: string[] = [];
  let spaced = false;
  pieces.forEach((text, index) => {
    for (let at = 0; at < text.length;) {
      const c = String.fromCodePoint(text.codePointAt(at)!);
      const space = /\s/.test(c);
      if (!space || !spaced) {
        const low = c.toLowerCase();
        const shown = space ? ' ' : [...low].length === 1 ? low : c;
        parts.push(shown);
        for (let unit = 0; unit < shown.length; unit++) { out.piece.push(index); out.start.push(at); out.end.push(at + c.length); }
      }
      spaced = space;
      at += c.length;
    }
  });
  out.text = parts.join('');
  return out;
}

/** The words to look for, folded; empty when there is nothing to look for. */
export const foldQuery = (query: string): string => fold([query.trim()]).text;

export interface Place { from: { piece: number; at: number }; to: { piece: number; at: number } }

/** Every place `pieces`, read one after the other, hold the words; they never overlap. */
export function places(pieces: string[], query: string): Place[] {
  const needle = foldQuery(query);
  if (!needle) return [];
  const { text, piece, start, end } = fold(pieces);
  const out: Place[] = [];
  for (let at = text.indexOf(needle); at >= 0; at = text.indexOf(needle, at + needle.length)) {
    const last = at + needle.length - 1;
    out.push({ from: { piece: piece[at], at: start[at] }, to: { piece: piece[last], at: end[last] } });
  }
  return out;
}

/** What a search of this agent's chats cannot reach: Noyce keeps no replies of agents that only have a terminal. */
export const notKept = (agent: string): string => (/^generic-cli(:|$)/.test(agent)
  ? 'This agent runs in its terminal. Its replies are there and are not searched here.' : '');

/** Searches messages held on this device: `texts` gives the pieces each one shows. */
export function findHere(texts: { id: string; pieces: string[] }[], query: string, near: string | null): Found {
  const messages: [string, number][] = [];
  let next: number | null = null;
  for (const { id, pieces } of texts) {
    if (id === near) next = messages.length;
    const count = places(pieces, query).length;
    if (count) messages.push([id, count]);
  }
  return { total: messages.reduce((sum, [, count]) => sum + count, 0), skipped: 0, messages, next: next ?? messages.length };
}
