// Keeps Tab and Shift+Tab inside an open modal, so keyboard users never reach the page beneath.
import { useEffect, type RefObject } from 'react';

const FOCUSABLE = 'a[href], button:not([disabled]), input:not([disabled]):not([type="hidden"]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])';

/**
 * Where Tab should go from `at` (an index into `count` focusable elements, -1 when focus is on
 * none of them): wraps from the last to the first and back, or `null` to let the browser move.
 */
export function trapTarget(at: number, count: number, backwards: boolean): number | null {
  if (count === 0) return null;
  if (at < 0) return backwards ? count - 1 : 0;
  if (backwards && at === 0) return count - 1;
  if (!backwards && at === count - 1) return 0;
  return null;
}

/** Traps Tab focus inside `container` while `active`. */
export function useFocusTrap(container: RefObject<HTMLElement | null>, active = true): void {
  useEffect(() => {
    if (!active) return;
    const onKey = (event: KeyboardEvent) => {
      const root = container.current;
      if (event.key !== 'Tab' || !root) return;
      // A dialog opened on top of this one (a confirmation over Settings) handles its own Tab.
      const focused = document.activeElement;
      const otherModal = focused?.closest?.('[aria-modal="true"]');
      if (otherModal && otherModal !== root && !root.contains(otherModal)) return;
      const items = [...root.querySelectorAll<HTMLElement>(FOCUSABLE)].filter((el) => el.offsetParent !== null || el === document.activeElement);
      const target = trapTarget(items.indexOf(document.activeElement as HTMLElement), items.length, event.shiftKey);
      if (target === null) {
        if (items.length === 0) event.preventDefault();
        return;
      }
      event.preventDefault();
      items[target].focus();
    };
    window.addEventListener('keydown', onKey, true);
    return () => window.removeEventListener('keydown', onKey, true);
  }, [container, active]);
}
