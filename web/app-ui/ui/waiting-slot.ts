// A browser opens six connections to one address. Questions the computer answers only when there is
// news hold one each, so only a few of them wait at the same time; the others ask again and again.
const MAX_WAITING = 2;
let waiting = 0;

/** A place among those that wait. The answer frees it; null when all are taken. */
export function takeWaitingSlot(): (() => void) | null {
  if (waiting >= MAX_WAITING) return null;
  waiting += 1;
  let mine = true;
  return () => { if (mine) waiting -= 1; mine = false; };
}
