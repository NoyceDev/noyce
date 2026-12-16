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
