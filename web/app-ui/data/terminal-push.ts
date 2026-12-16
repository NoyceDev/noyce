import type { HostCapabilities } from './host-selection';
import type { Reply } from './source';

export interface TerminalOutputFrame {
  session_id: string;
  data_b64: string;
  cols?: number;
  rows?: number;
}

export interface TerminalPushSource {
  connection?: { capabilities?: HostCapabilities | null };
  onTerminalOutput?: (fn: (frame: TerminalOutputFrame) => void) => () => void;
  command(request: Record<string, unknown>, reply: string, timeoutMs?: number): Promise<Reply>;
}

/** Returns true when the connected desktop advertises `terminal_push` and the link can subscribe. */
export function canUseTerminalPush(source: Pick<TerminalPushSource, 'connection' | 'onTerminalOutput'>): boolean {
  return Boolean(source.onTerminalOutput && source.connection?.capabilities?.features?.terminal_push);
}

/** Decodes a standard base64 string into raw terminal bytes without UTF-8 loss. */
export function decodeTerminalBytes(b64: string): Uint8Array {
  const bin = atob(b64);
  const out = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
  return out;
}

export interface TerminalTransportOptions {
  source: TerminalPushSource;
  sessionId: string;
  getSizing: () => { cols?: number; rows?: number };
  onFrame: (bytes: Uint8Array | null, meta: { reset: boolean; cols?: number; rows?: number; resized?: boolean }) => void;
  onError: (message: string) => void;
  onSizingRejected?: () => void;
  schedulePoll?: (fn: () => void, ms: number) => number;
  clearPoll?: (id: number) => void;
  isHidden?: () => boolean;
}

/**
 * Starts terminal output delivery: subscribes to `terminal_output` push frames after a
 * `terminal_screen` first paint when the desktop supports `terminal_push`, or falls back to
 * polling `terminal_screen` every 350 ms for older desktops.
 */
export function startTerminalTransport(opts: TerminalTransportOptions): {
  reattach: () => void;
  resize: () => void;
  /** Typed input reached the terminal: polling reads the echo now instead of at the next tick. */
  nudge: () => void;
  stop: () => void;
} {
  const {
    source,
    sessionId,
    getSizing,
    onFrame,
    onError,
    onSizingRejected,
    schedulePoll = (fn, ms) => window.setTimeout(fn, ms),
    clearPoll = (id) => window.clearTimeout(id),
    isHidden = () => typeof document !== 'undefined' && document.hidden,
  } = opts;

  let alive = true;
  let cursor = 0;
  let timer = 0;
  let subscribed = false;
  let stopListener: (() => void) | null = null;

  if (canUseTerminalPush(source) && source.onTerminalOutput) {
    stopListener = source.onTerminalOutput((frame) => {
      if (!alive || frame.session_id !== sessionId) return;
      const bytes = decodeTerminalBytes(frame.data_b64);
      onFrame(bytes.length ? bytes : null, { reset: false, cols: frame.cols, rows: frame.rows });
    });

    const startPush = () => {
      if (!alive) return;
      const sizing = getSizing();
      source.command({ type: 'terminal_screen', session_id: sessionId, after: cursor, ...sizing }, 'terminal_screen')
        .then((r: Reply) => {
          if (!alive) return;
          const cols = typeof r.cols === 'number' ? r.cols : undefined;
          const rows = typeof r.rows === 'number' ? r.rows : undefined;
          const bytes = Array.isArray(r.terminal_data) && r.terminal_data.length
            ? new Uint8Array(r.terminal_data as number[])
            : null;
          onFrame(bytes, { reset: Boolean(r.reset), cols, rows, resized: 'cols' in sizing });
          if (typeof r.cursor === 'number') cursor = r.cursor;
          onError('');
          if (!subscribed && alive) {
            subscribed = true;
            void source.command({ type: 'terminal_subscribe', session_id: sessionId, after: cursor, ...sizing }, 'terminal_subscribe_ack')
              .catch((e: Error) => {
                subscribed = false;
                if (alive) onError(e.message);
              });
          }
        })
        .catch((e: Error) => {
          if ('cols' in sizing) onSizingRejected?.();
          if (alive) onError(e.message);
        });
    };

    startPush();

    return {
      reattach: () => {
        // Ends the old stream first (handled in order, before the screen read below), so its frames
        // cannot repeat what the catch-up on the new subscribe sends.
        if (subscribed) void source.command({ type: 'terminal_unsubscribe', session_id: sessionId }, 'terminal_unsubscribe_ack').catch(() => undefined);
        subscribed = false;
        onError('');
        startPush();
      },
      resize: () => {
        if (!alive || !subscribed) return;
        const sizing = getSizing();
        if ('cols' in sizing) {
          void source.command({ type: 'terminal_subscribe', session_id: sessionId, ...sizing }, 'terminal_subscribe_ack')
            .catch(() => onSizingRejected?.());
        }
      },
      nudge: () => {},
      stop: () => {
        alive = false;
        stopListener?.();
        stopListener = null;
        if (subscribed) {
          subscribed = false;
          void source.command({ type: 'terminal_unsubscribe', session_id: sessionId }, 'terminal_unsubscribe_ack').catch(() => undefined);
        }
      },
    };
  }

  const poll = () => {
    if (!alive) return;
    inFlight = true;
    const sizing = getSizing();
    source.command({ type: 'terminal_screen', session_id: sessionId, after: cursor, ...sizing }, 'terminal_screen')
      .then((r: Reply) => {
        if (!alive) return;
        const cols = typeof r.cols === 'number' ? r.cols : undefined;
        const rows = typeof r.rows === 'number' ? r.rows : undefined;
        const bytes = Array.isArray(r.terminal_data) && r.terminal_data.length
          ? new Uint8Array(r.terminal_data as number[])
          : null;
        onFrame(bytes, { reset: Boolean(r.reset), cols, rows, resized: 'cols' in sizing });
        if (typeof r.cursor === 'number') cursor = r.cursor;
        onError('');
      })
      .catch((e: Error) => {
        if ('cols' in sizing) onSizingRejected?.();
        if (alive) onError(e.message);
      })
      .finally(() => {
        inFlight = false;
        if (!alive) return;
        // Right after typing, read again at once if more was typed meanwhile, else quickly for a
        // moment, so an echo shows within one round trip rather than up to a poll interval late.
        const delay = isHidden() ? 2000 : again ? 0 : Date.now() < fastUntil ? 40 : 350;
        again = false;
        timer = schedulePoll(poll, delay);
      });
  };
  let inFlight = false;
  let again = false;
  let fastUntil = 0;
  const pollNow = poll;
  poll();

  return {
    reattach: () => {
      clearPoll(timer);
      onError('');
      poll();
    },
    resize: () => {},
    nudge: () => {
      if (!alive) return;
      fastUntil = Date.now() + 1500;
      if (inFlight) { again = true; return; }
      clearPoll(timer);
      pollNow();
    },
    stop: () => {
      alive = false;
      clearPoll(timer);
    },
  };
}
