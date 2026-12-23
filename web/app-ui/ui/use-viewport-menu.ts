import { useLayoutEffect, useRef } from 'react';

/**
 * Keeps an absolutely positioned dropdown fully inside the viewport. When the menu would run past the
 * bottom edge it flips above its anchor (the parent element); when neither side fits it is clamped to
 * the roomier side and scrolls. It is drawn in the top layer at fixed coordinates, so no pane covers it
 * and no list it sits in clips it or fades it. Fixed sheets (phone) are left to their own CSS.
 */
export function useViewportMenu<T extends HTMLElement>(open: boolean, align: 'start' | 'end' = 'end') {
  const ref = useRef<T>(null);
  useLayoutEffect(() => {
    const menu = ref.current;
    const anchor = menu?.parentElement;
    if (!open || !menu || !anchor) return;
    let height = 0;
    const place = () => {
      const s = menu.style;
      s.position = ''; s.top = ''; s.bottom = ''; s.left = ''; s.right = ''; s.maxHeight = ''; s.zIndex = '';
      if (getComputedStyle(menu).position !== 'absolute') return;
      const gap = 4, margin = 8;
      const a = anchor.getBoundingClientRect();
      height = menu.scrollHeight;
      const natural = height + 2;
      const below = window.innerHeight - a.bottom - gap - margin;
      const above = a.top - gap - margin;
      if (!menu.popover) { menu.popover = 'manual'; menu.showPopover?.(); }
      s.position = 'fixed'; s.zIndex = '70';
      if (align === 'start') {
        s.right = 'auto'; s.left = `${Math.max(margin, Math.min(a.left, window.innerWidth - margin - menu.offsetWidth))}px`;
      } else { s.left = 'auto'; s.right = `${Math.max(margin, window.innerWidth - a.right)}px`; }
      if (natural <= below) { s.top = `${a.bottom + gap}px`; return; }
      if (natural <= above || above > below) {
        s.bottom = `${window.innerHeight - a.top + gap}px`; s.top = 'auto';
        if (natural > above) s.maxHeight = `${Math.max(120, above)}px`;
      } else { s.top = `${a.bottom + gap}px`; s.maxHeight = `${Math.max(120, below)}px`; }
    };
    place();
    // Its list may still be loading.
    const grown = new ResizeObserver(() => { if (menu.scrollHeight > height) place(); });
    grown.observe(menu);
    window.addEventListener('resize', place);
    return () => { grown.disconnect(); window.removeEventListener('resize', place); menu.removeAttribute('popover'); };
  }, [open, align]);
  return ref;
}
