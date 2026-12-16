/**
 * Native title tooltips are drawn by the OS and can stay on screen when the element under the
 * pointer changes without a pointer-leave (a click that swaps the layout, a scroll, a key press).
 * The guard takes the title off the hovered element and its ancestors at those moments and puts it
 * back as soon as the pointer is over something else, so a tooltip never outlives its element.
 */
export type TitledNode = {
  getAttribute(name: string): string | null;
  setAttribute(name: string, value: string): void;
  removeAttribute(name: string): void;
  parentElement: TitledNode | null;
  textContent?: string | null;
};

export type TooltipGuard = {
  /** Hide the tooltips of `target` and its ancestors until the pointer moves elsewhere. */
  suppress(target: TitledNode | null): void;
  /** The pointer is now over `target`: titles of anything else come back. */
  hover(target: TitledNode | null): void;
  restore(): void;
  readonly held: number;
};

export function createTooltipGuard(): TooltipGuard {
  let held: { node: TitledNode; title: string; named: boolean }[] = [];
  const restore = () => {
    for (const { node, title, named } of held) {
      if (node.getAttribute('title') === null) node.setAttribute('title', title);
      if (named) node.removeAttribute('aria-label');
    }
    held = [];
  };
  return {
    suppress(target) {
      restore();
      for (let node = target; node; node = node.parentElement) {
        const title = node.getAttribute('title');
        if (title === null) continue;
        // The title can be an icon control's only accessible name: keep it as the name while hidden.
        // A control with its own text is named by that text, so it keeps it.
        const named = node.getAttribute('aria-label') === null && node.getAttribute('aria-labelledby') === null
          && !(node.textContent ?? '').trim();
        if (named) node.setAttribute('aria-label', title);
        held.push({ node, title, named });
        node.removeAttribute('title');
      }
    },
    hover(target) {
      if (!held.length) return;
      for (let node = target; node; node = node.parentElement) if (held.some((h) => h.node === node)) return;
      restore();
    },
    restore,
    get held() { return held.length; },
  };
}

/** Wires the guard to the document; returns the cleanup. */
export function installTooltipGuard(doc: Document = document): () => void {
  const guard = createTooltipGuard();
  let over: TitledNode | null = null;
  const node = (event: Event) => (event.target instanceof Element ? event.target as unknown as TitledNode : null);
  let at = { x: -1, y: -1 };
  let frame = 0;
  const hide = () => guard.suppress(over);
  // Scroll and wheel fire many times a frame: hide once per frame.
  const hideSoon = () => {
    if (frame) return;
    frame = window.requestAnimationFrame(() => { frame = 0; hide(); });
  };
  // Same element, pointer moved: the tooltip may come back (a synthetic move keeps the position).
  const move = (event: Event) => {
    const { clientX, clientY } = event as PointerEvent;
    if (guard.held && (clientX !== at.x || clientY !== at.y)) guard.restore();
    at = { x: clientX, y: clientY };
  };
  const enter = (event: Event) => { over = node(event); guard.hover(over); };
  const leave = () => { over = null; guard.restore(); };
  const opts = { capture: true, passive: true } as const;
  const handlers: [string, EventListener][] = [
    ['pointerover', enter], ['pointerdown', (e) => { over = node(e); hide(); }], ['keydown', hide],
    ['wheel', hideSoon], ['scroll', hideSoon], ['pointermove', move], ['pointerleave', leave], ['blur', leave],
  ];
  for (const [type, fn] of handlers) doc.addEventListener(type, fn, opts);
  window.addEventListener('blur', leave);
  return () => {
    for (const [type, fn] of handlers) doc.removeEventListener(type, fn, opts);
    window.removeEventListener('blur', leave);
    if (frame) window.cancelAnimationFrame(frame);
    guard.restore();
  };
}
