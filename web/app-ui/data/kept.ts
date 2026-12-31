// What a page last showed, in memory only, so coming back to it shows that at once while it is
// read again behind it. What comes from a service on the internet is read again only when it is
// older than the page allows, or when the person asks. Never written to disk: closing Noyce forgets it.
import { useCallback, useRef, useState, type SetStateAction } from 'react';
import { type ChangeFeed, onDataChange, touches } from './changes';
import { keepSame } from './keep-same';
import type { Connection } from './source';

/** How many answers are kept for one computer; the one used longest ago goes first. */
const MOST = 80;

/** What a page reads from. The desktop's own API (settings) names the source it belongs to. */
export type Reader = ChangeFeed & { connection?: Pick<Connection, 'state' | 'desktopId' | 'onChange'>; owner?: Reader };
const NONE: Reader = {};
type Entry = { value: unknown; at: number };
const shelves = new WeakMap<object, Map<string, Entry>>();

/** Another computer behind the same connection has its own answers. */
const nameOf = (source: Reader, key: string) => `${(source.owner ?? source).connection?.desktopId ?? ''}\n${key}`;

function shelfOf(reader: Reader): Map<string, Entry> {
  const source = reader.owner ?? reader;
  const known = shelves.get(source);
  if (known) return known;
  const shelf = new Map<string, Entry>();
  shelves.set(source, shelf);
  onDataChange(source, (change) => {
    // Another profile sees other things.
    if (change.topics.includes('profiles')) { shelf.clear(); return; }
    // What was cleared or deleted with Jake elsewhere must not show again, not even for a moment.
    if (touches(change, ['jake'])) for (const name of shelf.keys()) if (name.includes('\njake ')) shelf.delete(name);
    // Any setting may matter to any page, and after a lost connection (`*`) nobody knows what
    // changed. They still show at once, and are read again.
    if (touches(change, ['settings'])) for (const entry of shelf.values()) entry.at = -Infinity;
  });
  let desktop = source.connection?.desktopId;
  source.connection?.onChange(() => {
    const { state, desktopId } = source.connection!;
    if (state === 'signed-out' || desktopId !== desktop) shelf.clear();
    desktop = desktopId;
  });
  return shelf;
}

export function readKept<T>(source: Reader, key: string): T | undefined {
  return shelfOf(source).get(nameOf(source, key))?.value as T | undefined;
}

/** How many milliseconds ago this was read; Infinity when it is not kept. */
export function keptAge(source: Reader, key: string): number {
  const at = shelfOf(source).get(nameOf(source, key))?.at;
  return at === undefined ? Infinity : performance.now() - at;
}

export function keep(source: Reader, key: string, value: unknown): void {
  const shelf = shelfOf(source);
  const name = nameOf(source, key);
  shelf.delete(name);
  shelf.set(name, { value, at: performance.now() });
  if (shelf.size > MOST) shelf.delete(shelf.keys().next().value as string);
}

/**
 * `useState` for what a page reads from its computer: it starts with what was read last under
 * `key`, and `empty` when that was never. With another `key` (a tab, a filter) it shows what is
 * kept under that one at once. The setter belongs to the key it was made for, so a late answer
 * lands under its own question.
 */
export function useKept<T>(reader: Reader | null, key: string, empty: T): [T, (next: SetStateAction<T>) => void] {
  const source = reader ?? NONE;
  const start = useRef(empty);
  const [now, setNow] = useState(() => ({ source, key, value: readKept<T>(source, key) ?? empty }));
  let shown = now;
  if (now.key !== key || now.source !== source) {
    shown = { source, key, value: readKept<T>(source, key) ?? start.current };
    setNow(shown);
  }
  const latest = useRef(shown);
  latest.current = shown;
  const set = useCallback((next: SetStateAction<T>) => {
    const here = latest.current.key === key && latest.current.source === source;
    const before = here ? latest.current.value : readKept<T>(source, key) ?? start.current;
    const value = keepSame(before, typeof next === 'function' ? (next as (was: T) => T)(before) : next);
    keep(source, key, value);
    if (!here) return;
    latest.current = { source, key, value };
    setNow((was) => (was.key === key && was.source === source && !Object.is(was.value, value) ? { source, key, value } : was));
  }, [source, key]);
  return [shown.value, set];
}
