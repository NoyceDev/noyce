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
  let held: { node: TitledNode; title: string }[] = [];
  const restore = () => {
    for (const { node, title } of held) if (node.getAttribute('title') === null) node.setAttribute('title', title);
    held = [];
  };
  return {
    suppress(target) {
      restore();
      for (let node = target; node; node = node.parentElement) {
        const title = node.getAttribute('title');
        if (title === null) continue;
        held.push({ node, title });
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
  const hide = () => guard.suppress(over);
  const enter = (event: Event) => { over = node(event); guard.hover(over); };
  const leave = () => { over = null; guard.restore(); };
  const opts = { capture: true, passive: true } as const;
  const handlers: [string, EventListener][] = [
    ['pointerover', enter], ['pointerdown', (e) => { over = node(e); hide(); }], ['keydown', hide],
    ['wheel', hide], ['scroll', hide], ['pointerleave', leave], ['blur', leave],
  ];
  for (const [type, fn] of handlers) doc.addEventListener(type, fn, opts);
  window.addEventListener('blur', leave);
  return () => {
    for (const [type, fn] of handlers) doc.removeEventListener(type, fn, opts);
    window.removeEventListener('blur', leave);
    guard.restore();
  };
}
