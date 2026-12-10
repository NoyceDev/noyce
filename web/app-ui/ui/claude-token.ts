// Settings > Agents > long-lived Claude token: the words the section shows. The desktop never
// sends the token back, only whether one is saved and its last four characters.

export type ClaudeTokenOutcome = 'works' | 'rejected' | 'not_installed' | 'error';

export type ClaudeTokenTest = { ok: boolean; outcome: ClaudeTokenOutcome; message: string; at: string };

export type LongLivedProvider = { id: string; name: string; supported: boolean; note: string };

export type ClaudeTokenState = {
  configured: boolean;
  hint: string | null;
  enabled: boolean;
  in_use: boolean;
  last_test: ClaudeTokenTest | null;
  failing: { reason: string; at: string } | null;
  macos: boolean;
  store_error?: string;
  result?: ClaudeTokenTest;
  other_providers?: LongLivedProvider[];
};

/** The command that prints a token. */
export const SETUP_COMMAND = 'claude setup-token';

/** "Saved, ends in …abcd", or what is known when the hint could not be read. */
export function savedLabel(state: Pick<ClaudeTokenState, 'configured' | 'hint'>): string {
  if (!state.configured) return 'No token saved';
  return state.hint ? `Saved, ends in …${state.hint}` : 'Saved';
}

/** One short status for the section's switch row. */
export function statusLabel(state: ClaudeTokenState): { text: string; tone: 'ok' | 'warn' | '' } {
  if (!state.configured) return { text: 'Not set up', tone: '' };
  if (state.failing) return { text: 'Not working', tone: 'warn' };
  if (!state.enabled) return { text: 'Off', tone: '' };
  return state.in_use ? { text: 'In use', tone: 'ok' } : { text: 'Saved', tone: '' };
}

/** A date the person can read, in their own locale; the raw value if it does not parse. */
export function when(at: string, locale?: string): string {
  const date = new Date(at);
  if (Number.isNaN(date.getTime())) return at;
  return date.toLocaleString(locale, { dateStyle: 'medium', timeStyle: 'short' });
}

/** The line under the Test button. */
export function testLine(test: ClaudeTokenTest, locale?: string): string {
  const prefix = test.ok ? 'Test passed' : 'Test failed';
  return `${prefix} ${when(test.at, locale)}. ${test.message}`;
}

/** Checks a pasted value before it is sent; returns what to fix, or '' when it can be sent. */
export function tokenProblem(raw: string): string {
  const token = raw.trim();
  if (!token) return `Paste the token that ${SETUP_COMMAND} printed, then choose Save.`;
  if (/\s/.test(token)) return 'That does not look like a Claude token: it has spaces or line breaks in the middle. Copy the token again as one line and paste it.';
  if (token.length < 20) return `That is too short to be a Claude token. Copy the whole line that ${SETUP_COMMAND} printed and paste it again.`;
  return '';
}
