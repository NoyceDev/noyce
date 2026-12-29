export type NativeQueueItem = { id: string; text: string };

/** Returns the button label and tooltip for `Send now` based on the host's delivery mode. It adds the
 * message to the running turn or the agent's own queue where the agent can, and else stops the turn. */
export function sendNowLabel(mode?: string | null): { label: string; title: string } {
  if (mode === 'steer' || mode === 'background' || mode === 'native_queue') {
    return { label: 'Send now', title: 'Add this to the running turn without stopping anything' };
  }
  return { label: 'Send now', title: 'Send now. Stops the current turn if the agent is busy' };
}

/** What a Send now receipt means for the person, from the daemon's own words when it gives them. */
export type SendNowReceipt = { text: string; needsInterrupt: boolean; uncertain: boolean; delivered: boolean };

export function sendNowReceipt(ack: Record<string, unknown> | null | undefined): SendNowReceipt {
  const delivery = typeof ack?.delivery === 'string' ? ack.delivery : null;
  const needsInterrupt = ack?.needs_interrupt === true;
  const uncertain = delivery === 'uncertain';
  const delivered = delivery === 'delivered';
  if (typeof ack?.message === 'string' && ack.message) return { text: ack.message, needsInterrupt, uncertain, delivered };
  // An older desktop answers without a delivery state: say only what its mode proves.
  const mode = ack?.send_now_mode;
  const text = mode === 'steer' ? 'Added to the running turn.'
    : ack?.interrupted === true ? 'Stopped the turn. The message goes next.'
      : 'Queued for when the agent is ready.';
  return { text, needsInterrupt, uncertain, delivered };
}

/** Normalizes native terminal queued items (strings or `{ id, text }` objects) into read-only rows. */
export function normalizeNativeQueue(raw: unknown): NativeQueueItem[] {
  if (!Array.isArray(raw)) return [];
  const items: NativeQueueItem[] = [];
  for (let i = 0; i < raw.length; i++) {
    const entry = raw[i];
    if (typeof entry === 'string') {
      const text = entry.trim();
      if (text) items.push({ id: `native-${i}`, text });
    } else if (entry && typeof entry === 'object' && typeof (entry as { text?: unknown }).text === 'string') {
      const obj = entry as { id?: unknown; text: string };
      const text = obj.text.trim();
      if (text) {
        const id = typeof obj.id === 'string' && obj.id ? obj.id : `native-${i}`;
        items.push({ id, text });
      }
    }
  }
  return items;
}

/**
 * Sends the whole queue in order: the first now without stopping work, the rest one per turn as
 * the agent finishes each. An older desktop without `send_all` would have stopped every turn, so
 * it is asked to update instead.
 */
export async function sendAllQueued(
  command: (request: Record<string, unknown>, reply: string) => Promise<unknown>,
  sessionId: string,
): Promise<{ text: string; remaining: number }> {
  try {
    const ack = (await command({ type: 'send_all', session_id: sessionId }, 'send_all_ack')) as Record<string, unknown> | null;
    const remaining = typeof ack?.remaining === 'number' ? ack.remaining : 0;
    return { text: typeof ack?.message === 'string' ? ack.message : 'Sending in order.', remaining };
  } catch (err) {
    const msg = err instanceof Error ? err.message : '';
    if (/unsupported|unknown/i.test(msg)) throw new Error('Update Noyce on your computer to use Send all.');
    throw err;
  }
}
