/** Pointer drag width (px) below which the left sidebar collapses instead of clamping at minWidth. */
export const SIDEBAR_COLLAPSE_THRESHOLD = 120;

/** Returns true when a dragged sidebar width is past the collapse threshold. */
export function shouldCollapseSidebar(width: number): boolean {
  return width < SIDEBAR_COLLAPSE_THRESHOLD;
}

/**
 * Whether the left sidebar is open for a layout. The phone layout keeps it closed until asked for;
 * a wide layout restores what the user last chose, so a visit to the phone layout never leaves it collapsed.
 */
export function sidebarOpenFor(phone: boolean, stored: string | null): boolean {
  return phone ? false : stored !== 'closed';
}
