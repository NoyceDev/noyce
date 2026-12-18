// A popover (a menu or a non-modal dialog opened from a button) takes focus when it opens and gives
// it back to its button when it closes, so a keyboard or screen reader user is never left on the page.
import { useLayoutEffect, useRef } from 'react';

const CONTROL = '[role^="menuitem"], button:not(.menu-close), input:not([type="hidden"]), select, textarea';
const shown = (el: HTMLElement) => el.getClientRects().length > 0 && !el.matches(':disabled, [aria-disabled="true"]');

/** Where focus lands in a popover: its chosen item, else its first control, else Close, else itself. */
export function popoverStart(pop: HTMLElement): HTMLElement {
  const first = (selector: string) => [...pop.querySelectorAll<HTMLElement>(selector)].find(shown);
  return first('[role^="menuitem"][aria-checked="true"]') ?? first(CONTROL) ?? first('.menu-close') ?? pop;
}

/**
 * Moves focus into the popover `find` returns when `open` turns on, and back to `opener` (or what
 * had focus before) when it turns off and focus would otherwise fall to the page. `open` may name
 * which popover is open: going from one straight to another keeps the first one's opener.
 */
export function usePopoverFocus(open: unknown, find: () => HTMLElement | null | undefined, opener?: () => HTMLElement | null | undefined) {
  const from = useRef<HTMLElement | null>(null);
  const was = useRef(open);
  useLayoutEffect(() => {
    const before = was.current;
    was.current = open;
    const active = document.activeElement;
    if (!open) {
      if (before && (!active || active === document.body)) from.current?.focus();
      return;
    }
    if (!before) from.current = opener?.() ?? (active instanceof HTMLElement && active !== document.body ? active : null);
    const pop = find();
    if (pop && !pop.contains(document.activeElement)) popoverStart(pop).focus();
    // eslint-disable-next-line react-hooks/exhaustive-deps -- only when it opens, closes or switches
  }, [open]);
  return from;
}
