// Pure loading-state copy and timing helpers shared by Skeleton.tsx and unit tests.

/** Wait before showing a calm "still loading" notice (12 seconds: inside the 10-15s window). */
export const SLOW_LOADING_MS = 12_000;

const endSentence = (text: string): string => {
  const clean = text.trim();
  if (!clean) return '';
  return /[.!?]$/.test(clean) ? clean : `${clean}.`;
};

/** Calm plain-English notice shown when a view takes longer than usual to load. */
export function slowLoadingMessage(what?: string, hint?: string): string {
  const target = (what || 'this view').trim();
  const detail = hint ? endSentence(hint) : 'It may be taking longer than usual.';
  return `Still loading ${target}. ${detail}`;
}

/** Plain-English failure copy: what went wrong, why, and how to recover. */
export function loadErrorMessage(what: string, reason?: string, recovery?: string): string {
  const target = what.trim() || 'this view';
  const why = (reason || 'the desktop did not answer').trim().replace(/[.!?]+$/, '');
  // A reason that already says what to do is not followed by a second, different advice.
  const advised = recovery === undefined && /[.!?;:] /.test(why);
  const next = advised ? '' : endSentence(recovery ?? 'Check that Noyce is running, then retry.');
  return `Could not load ${target}: ${why}. ${next}`.trim();
}
