const shown = new WeakMap<HTMLElement, unknown>();

/** Scrolls `strip` sideways just enough to show `tab`. Only the strip moves, never the page. */
export function scrollTabIntoStrip(strip: HTMLElement, tab: HTMLElement, pad = 24): void {
  if (strip.scrollWidth <= strip.clientWidth) return;
  const s = strip.getBoundingClientRect();
  const t = tab.getBoundingClientRect();
  if (t.left < s.left + pad) strip.scrollBy({ left: t.left - s.left - pad });
  else if (t.right > s.right - pad) strip.scrollBy({ left: t.right - s.right + pad });
}

/** Ref callback for a `.tab-strip`: when the selected tab changes (`key`), scroll it into view, so
 *  a tab picked from elsewhere (a menu, the Overview, a new pane) never stays hidden past the edge.
 *  Re-renders with the same key leave the strip where the person scrolled it. */
export function revealActiveTab(strip: HTMLElement | null, key: unknown): void {
  if (!strip || shown.get(strip) === key) return;
  shown.set(strip, key);
  requestAnimationFrame(() => {
    const tab = strip.querySelector<HTMLElement>('[aria-selected="true"], [aria-pressed="true"]');
    if (tab) scrollTabIntoStrip(strip, tab);
  });
}
