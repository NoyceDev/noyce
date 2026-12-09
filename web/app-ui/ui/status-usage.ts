// The footer's limits strip: which accounts get a chip, so the strip stays one line.

/** Above this many accounts the footer shows one chip per agent (the account closest to its
 * limit) and a "+N" button for the rest, so the strip stays one line. */
export const FOOTER_MAX_CHIPS = 4;

/** The accounts the footer shows and how many it folds into "+N". */
export function condenseUsage<T extends { provider: string; headline: { leftPct: number | null } | null; windows: { leftPct: number | null }[] }>(usage: T[], max = FOOTER_MAX_CHIPS): { shown: T[]; more: number } {
  if (usage.length <= max) return { shown: usage, more: 0 };
  const left = (p: T) => (p.headline ?? p.windows[0])?.leftPct ?? 101;
  const worst = new Map<string, T>();
  for (const p of usage) {
    const seen = worst.get(p.provider);
    if (!seen || left(p) < left(seen)) worst.set(p.provider, p);
  }
  const shown = usage.filter((p) => worst.get(p.provider) === p).slice(0, max);
  return { shown, more: usage.length - shown.length };
}

/** Format a limit window label for the status tooltip without repeating the window name. */
export function windowTipLabel(windowName: string, rawLabel: string): string {
  const raw = rawLabel.trim();
  if (!raw) return windowName;
  if (raw.toLowerCase().includes(windowName.toLowerCase())) {
    return raw.toLowerCase() === windowName.toLowerCase() ? windowName : raw;
  }
  return `${windowName} (${raw})`;
}

/** "Weekly 25% left": one framing for every limit number, always naming the window it is for. */
export function leftWithWindow(windowLabel: string, leftPct: number): string {
  const label = windowLabel.trim();
  const pct = `${Math.round(Math.max(0, Math.min(100, leftPct)))}% left`;
  return label ? `${label} ${pct}` : pct;
}
