/** Pointer drag width (px) below which the left sidebar collapses instead of clamping at minWidth. */
export const SIDEBAR_COLLAPSE_THRESHOLD = 120;

/** Returns true when a dragged sidebar width is past the collapse threshold. */
export function shouldCollapseSidebar(width: number): boolean {
  return width < SIDEBAR_COLLAPSE_THRESHOLD;
}
