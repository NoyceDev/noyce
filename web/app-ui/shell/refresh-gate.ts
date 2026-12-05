/** Whether a list refresh is running and whether another was asked for meanwhile. */
export type RefreshGate = { running: boolean; again: boolean };

export function newRefreshGate(): RefreshGate {
  return { running: false, again: false };
}

/**
 * Runs one refresh at a time. A refresh asked for while one is still running is folded into a
 * single `rerun` after it ends, so a slow computer gets one round of reads at a time instead of a
 * new round every time an agent writes (which only made every read slower).
 */
export function gatedRefresh(gate: RefreshGate, start: () => Promise<unknown>, rerun: () => void): void {
  if (gate.running) {
    gate.again = true;
    return;
  }
  gate.running = true;
  void Promise.resolve()
    .then(start)
    .catch(() => undefined)
    .finally(() => {
      gate.running = false;
      if (gate.again) {
        gate.again = false;
        rerun();
      }
    });
}
