// Finds web addresses on a terminal's screen, also ones that go on over several rows. Pure, so it can
// be tested without a terminal.

/** Rows looked at before and after the one under the pointer: enough for a long sign-in address. */
const REACH = 40;
const ADDRESS = /https?:\/\/[^\s"'<>`{}|\\^]+/gi;

/** Without the full stop, comma or closing bracket of the sentence around it. */
function trimmed(address) {
  let end = address.length;
  for (;;) {
    const last = address[end - 1];
    const text = address.slice(0, end);
    if (/[.,;:!?*]/.test(last)) end -= 1;
    else if (last === ')' && text.split(')').length > text.split('(').length) end -= 1;
    else if (last === ']' && text.split(']').length > text.split('[').length) end -= 1;
    else return text;
  }
}

/**
 * The addresses that touch row `y`, each with its first and last cell (both included, from 0).
 *
 * A row goes on in the next one when the terminal wrapped it. tmux and agents that draw their own
 * screen break the text themselves and leave no mark: there it goes on when the row is full to its
 * last cell and the next one starts with text at once.
 *
 * @param {(y: number) => { text: string, wrapped: boolean } | undefined} row `text` has one character for each cell, a space for an empty one; `wrapped`: goes on from the row before
 * @param {number} y
 * @param {number} cols
 * @returns {{ url: string, start: { x: number, y: number }, end: { x: number, y: number } }[]}
 */
export function linksOnRow(row, y, cols) {
  const goesOn = (from) => {
    const [here, next] = [row(from), row(from + 1)];
    if (!here || !next) return false;
    return next.wrapped || (/\S/.test(here.text[cols - 1] ?? ' ') && /^(?!https?:\/\/)\S/i.test(next.text));
  };
  let first = y;
  while (y - first < REACH && goesOn(first - 1)) first -= 1;
  let last = y;
  while (last - y < REACH && goesOn(last)) last += 1;
  let text = '';
  for (let at = first; at <= last; at += 1) text += (row(at)?.text ?? '').slice(0, cols).padEnd(cols);
  const cell = (at) => ({ x: at % cols, y: first + Math.floor(at / cols) });
  return [...text.matchAll(ADDRESS)]
    .map((it) => ({ url: trimmed(it[0]), at: it.index }))
    .filter((it) => URL.canParse(it.url))
    .map((it) => ({ url: it.url, start: cell(it.at), end: cell(it.at + it.url.length - 1) }))
    .filter((it) => it.start.y <= y && it.end.y >= y);
}
