/** Index of the shown lightbox picture after moving `by` places, wrapping at both ends. */
export function lightboxStep(index: number, by: number, count: number): number {
  return count > 0 ? (index + by + count) % count : 0;
}
