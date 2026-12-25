// Every read from the computer makes new objects, also when nothing changed. Keeping the ones on
// screen lets React leave alone what they are drawn into.

const plain = (value: unknown): value is Record<string, unknown> => {
  if (typeof value !== 'object' || value === null) return false;
  const proto = Object.getPrototypeOf(value) as unknown;
  return proto === Object.prototype || proto === null;
};
const nameOf = (value: unknown): unknown => (plain(value) ? value.id ?? value.key : undefined);

/**
 * `next`, with every part that equals the one in `prev` taken from `prev`; `prev` itself when
 * nothing changed. Items of a list are compared by their `id` (or `key`), so a moved one is kept too.
 */
export function keepSame<T>(prev: T, next: T): T {
  return keep(prev, next) as T;
}

function keep(prev: unknown, next: unknown): unknown {
  if (Object.is(prev, next)) return prev;
  if (Array.isArray(prev) && Array.isArray(next)) {
    const named = nameOf(next[0]) === undefined ? null : new Map(prev.map((item: unknown) => [nameOf(item), item]));
    const out = next.map((item: unknown, i) => keep(named ? named.get(nameOf(item)) : prev[i], item));
    return out.length === prev.length && out.every((item, i) => item === prev[i]) ? prev : out;
  }
  if (prev instanceof Map && next instanceof Map) {
    const out = new Map([...next].map(([key, value]) => [key, keep(prev.get(key), value)]));
    return out.size === prev.size && [...out].every(([key, value]) => prev.has(key) && prev.get(key) === value) ? prev : out;
  }
  if (!plain(prev) || !plain(next)) return next;
  const keys = Object.keys(next);
  const out: Record<string, unknown> = {};
  for (const key of keys) out[key] = keep(prev[key], next[key]);
  return keys.length === Object.keys(prev).length && keys.every((key) => key in prev && out[key] === prev[key]) ? prev : out;
}
