// What a background task prints, as the computer sends it (`task_output`): whole lines that are
// added, and the line being written, which replaces the one before.

export interface OutputReply {
  task?: { id: string; label: string; state: string; elapsed_seconds: number | null };
  /** Why the output is missing or not all there, in plain words. */
  notice?: string | null;
  text?: string;
  line?: string;
  next?: number;
  seen?: number;
  fresh?: boolean;
  cut?: boolean;
}

export interface Output {
  text: string;
  line: string;
  /** Earlier output is not in `text`. */
  cut: boolean;
  /** What to ask with next time. */
  after?: number;
  seen?: number;
}

export const NOTHING: Output = { text: '', line: '', cut: false };
/** The most of an output a page keeps. */
export const KEPT_CHARS = 400_000;

export function nextOutput(now: Output, reply: OutputReply): Output {
  if (reply.text === undefined || reply.seen === undefined) return now;
  let text = reply.fresh ? reply.text : now.text + reply.text;
  let cut = Boolean(reply.cut);
  if (text.length > KEPT_CHARS) {
    text = text.slice(text.indexOf('\n', text.length - KEPT_CHARS) + 1);
    cut = true;
  } else if (!reply.fresh) cut ||= now.cut;
  return { text, line: reply.line ?? '', cut, after: reply.next, seen: reply.seen };
}

/** An unknown state is not an end: Antigravity does not always write that a task ended. */
export const taskEnded = (state: string | undefined) => state === 'completed' || state === 'failed' || state === 'stopped';
