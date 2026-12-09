export type NativeQueueItem = { id: string; text: string };

/** Returns the button label and tooltip for `Send now` based on the host's delivery mode. */
export function sendNowLabel(mode?: string | null): { label: string; title: string } {
  if (mode === 'interrupt') {
    return {
      label: 'Interrupt and send',
      title: 'Interrupt the current turn and send this now',
    };
  }
  if (mode === 'steer' || mode === 'background') {
    return {
      label: 'Send now',
      title: 'Send this message now',
    };
  }
  return {
    label: 'Send now',
    title: 'Stop the current turn and send this next',
  };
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
 * Delivers every queued message as its own separate turn via `send_all`,
 * falling back to sequential `send_now` calls when the daemon does not support `send_all` yet.
 */
export async function sendAllQueued(
  command: (request: Record<string, unknown>, reply: string) => Promise<unknown>,
  sessionId: string,
  items: { id: string }[],
): Promise<void> {
  try {
    await command({ type: 'send_all', session_id: sessionId }, 'send_all_ack');
  } catch (err) {
    const msg = err instanceof Error ? err.message : '';
    if (!/unsupported|unknown/i.test(msg)) throw err;
    for (const item of items) {
      await command({ type: 'send_now', session_id: sessionId, id: item.id }, 'send_now_ack');
    }
  }
}
