// Arrow-key movement for tab lists and radio groups: one Tab stop for the group, arrows move
// between its items (wrapping), Home and End jump to the ends.

/** The item index an arrow, Home or End key moves to, or null for any other key. */
export function rovingIndex(key: string, at: number, count: number): number | null {
  if (count <= 0) return null;
  switch (key) {
    case 'ArrowRight':
    case 'ArrowDown':
      return (at + 1) % count;
    case 'ArrowLeft':
    case 'ArrowUp':
      return (at - 1 + count) % count;
    case 'Home':
      return 0;
    case 'End':
      return count - 1;
    default:
      return null;
  }
}

/**
 * Key handler for a group whose items are its `[role=tab]` or `[role=radio]` buttons: picks the
 * next item, focuses it and calls `select` with its index (selection follows focus).
 */
export function onRovingKey(event: React.KeyboardEvent<HTMLElement>, select: (index: number) => void): void {
  const items = [...event.currentTarget.querySelectorAll<HTMLElement>('[role="tab"]:not([disabled]), [role="radio"]:not([disabled])')];
  const at = items.indexOf(document.activeElement as HTMLElement);
  const next = rovingIndex(event.key, Math.max(at, 0), items.length);
  if (next === null) return;
  event.preventDefault();
  items[next].focus();
  select(next);
}

/**
 * Key handler for a `[role=menu]`: Up and Down move focus between its items (wrapping), Home and
 * End jump to the ends. Unlike a radio group, focus never chooses; Enter or Space does. Given
 * `close`, Tab closes the menu and gives focus back to its button (the open `aria-haspopup="menu"`
 * button beside it), so Tab moves on from there, as in the composer's menus.
 */
export function onMenuKey(event: React.KeyboardEvent<HTMLElement>, close?: () => void): void {
  if (event.key === 'Tab' && close) {
    event.currentTarget.parentElement?.querySelector<HTMLElement>('[aria-haspopup="menu"][aria-expanded="true"]')?.focus();
    close();
    return;
  }
  if (!['ArrowDown', 'ArrowUp', 'Home', 'End'].includes(event.key)) return;
  const items = [...event.currentTarget.querySelectorAll<HTMLElement>('[role^="menuitem"]:not([disabled])')];
  const next = rovingIndex(event.key, Math.max(items.indexOf(document.activeElement as HTMLElement), 0), items.length);
  if (next === null) return;
  event.preventDefault();
  items[next].focus();
}
