import { expect, type Locator } from '@playwright/test';

/** Makes `box` (a pane, or the box a pane fills) `width` px wide, whatever the window and the other panes leave it. */
export async function setWidth(box: Locator, width: number) {
  await box.evaluate((el, px) => {
    const style = (el as HTMLElement).style;
    style.setProperty('width', `${px}px`, 'important');
    style.setProperty('min-width', '0', 'important');
    style.setProperty('flex', 'none', 'important');
  }, width);
}

/**
 * A pane's header (`.diff-head`) at the width it has now: Close, its last control, ends the first row
 * (the row of the pane's name), the name keeps some room, and no control is cut off, is under Close or
 * makes the header scroll sideways. Returns the header's width and the controls that wrapped under the name.
 */
export async function expectCloseEndsFirstRow(head: Locator, label: string) {
  const row = await head.evaluate((el) => {
    const box = (it: Element) => it.getBoundingClientRect();
    const edge = box(el);
    const name = box(el.querySelector(':scope > .grow')!);
    const close = el.lastElementChild!;
    const shown = [...el.children].filter((it) => box(it).width > 0);
    const say = (it: Element) => it.getAttribute('aria-label') || it.textContent?.trim().slice(0, 24) || it.className;
    const onFirstRow = (it: Element) => box(it).top < name.bottom - 1 && box(it).bottom > name.top + 1;
    const covers = (a: DOMRect, b: DOMRect) => a.left < b.right - 0.5 && b.left < a.right - 0.5 && a.top < b.bottom - 0.5 && b.top < a.bottom - 0.5;
    return {
      width: Math.round(edge.width),
      name: Math.round(name.width),
      closeIsIcon: close.matches('button.icon-btn'),
      closeOnFirstRow: onFirstRow(close),
      // From the right edge of Close to the right edge of the header.
      closeFromEnd: Math.round(edge.right - box(close).right),
      sideways: el.scrollWidth - el.clientWidth,
      cut: shown.filter((it) => box(it).left < edge.left - 0.5 || box(it).right > edge.right + 0.5).map(say),
      underClose: shown.filter((it) => it !== close && covers(box(it), box(close))).map(say),
      wrapped: shown.filter((it) => !onFirstRow(it)).map(say),
    };
  });
  const at = `${label}, header ${row.width} px`;
  expect(row.closeIsIcon, `${at}: the last control is Close`).toBe(true);
  expect(row.closeOnFirstRow, `${at}: Close is on the first row`).toBe(true);
  expect(row.closeFromEnd, `${at}: Close is at the end of the row`).toBeGreaterThanOrEqual(0);
  expect(row.closeFromEnd, `${at}: Close is at the end of the row`).toBeLessThanOrEqual(20);
  expect(row.cut, `${at}: no control is past the header's edge`).toEqual([]);
  expect(row.underClose, `${at}: nothing is under Close`).toEqual([]);
  expect(row.sideways, `${at}: the header does not scroll sideways`).toBeLessThanOrEqual(1);
  expect(row.name, `${at}: the name keeps some room`).toBeGreaterThanOrEqual(40);
  return { width: row.width, wrapped: row.wrapped };
}
