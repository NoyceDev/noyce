// Report a problem: the draft, its checks, the request the app sends and the words for each outcome.
// Pure functions, so every message and rule is covered by unit tests.

export type ReportKind = 'bug' | 'problem' | 'feedback';
export const REPORT_KINDS: [ReportKind, string][] = [['bug', 'Bug'], ['problem', 'Problem'], ['feedback', 'Feedback']];
export const MAX_DESCRIPTION = 10_000;
export const SUPPORT_EMAIL = 'support@noyce.dev';

export interface Draft {
  kind: ReportKind;
  description: string;
  email: string;
  includeLogs: boolean;
  includeDevice: boolean;
}

export const emptyDraft = (): Draft => ({ kind: 'bug', description: '', email: '', includeLogs: false, includeDevice: false });

/** The exact text the person can read before it is attached. */
export interface Diagnostics { logs: string; device_details: string; version: string; log_files: number }

export function isEmail(value: string): boolean {
  return value.length <= 254 && /^[^\s@<>,;"']+@[^\s@<>,;"']+\.[^\s@<>,;"']+$/.test(value);
}

/** What is wrong with the draft, field by field. Empty when it can be sent. */
export function draftProblems(d: Draft): { description?: string; email?: string } {
  const out: { description?: string; email?: string } = {};
  const text = d.description.trim();
  if (!text) out.description = 'Describe what happened so we can look into it.';
  else if (text.length > MAX_DESCRIPTION) out.description = `The description is ${text.length.toLocaleString('en-US')} characters. The limit is 10,000. Shorten it to send.`;
  const email = d.email.trim();
  if (email && !isEmail(email)) out.email = 'That email address does not look right. Fix it or clear it to send without a reply address.';
  return out;
}

/**
 * The body for the daemon. Logs and device details are included only when their box is ticked and
 * the text the person previewed is the text sent.
 */
export function buildRequest(d: Draft, diag: Diagnostics | null): Record<string, unknown> {
  const email = d.email.trim();
  return {
    kind: d.kind,
    description: d.description.trim(),
    ...(email ? { email } : {}),
    ...(d.includeLogs && diag ? { logs: diag.logs } : {}),
    ...(d.includeDevice && diag ? { device_details: diag.device_details } : {}),
  };
}

/** True when a ticked box has no text to send yet (it did not load), so sending must wait. */
export function missingDiagnostics(d: Draft, diag: Diagnostics | null): boolean {
  return (d.includeLogs || d.includeDevice) && !diag;
}

export function diagnosticsPath(email: string): string {
  const e = email.trim();
  return isEmail(e) ? `support/diagnostics?reply_email=${encodeURIComponent(e)}` : 'support/diagnostics';
}

/** Turns any failure into what happened and how to recover, and says the text is kept. */
export function failureMessage(error: unknown): string {
  const message = error instanceof Error ? error.message.trim() : '';
  if (message && /your text is kept|Check the draft|send again/i.test(message)) return message;
  if (error instanceof DOMException && (error.name === 'TimeoutError' || error.name === 'AbortError')) {
    return 'Sending took too long, so we stopped. Check your connection and send again; your text is kept.';
  }
  if (error instanceof TypeError || !message) {
    return 'Noyce on this computer did not answer. Restart Noyce and send again; your text is kept.';
  }
  return `${message.replace(/[.\s]*$/, '')}. Send again in a moment; your text is kept.`;
}

export function diagnosticsFailureMessage(error: unknown, what: string): string {
  const why = error instanceof Error && error.message ? ` (${error.message.replace(/[.\s]*$/, '')})` : '';
  return `Couldn't read the ${what} on this computer${why}. Try again, or untick it to send without.`;
}

/** The success text: it was sent, where replies go, and whether the confirmation email went out. */
export function successMessage(email: string, confirmationSent: boolean): { title: string; detail: string } {
  const to = email.trim();
  if (!to) return { title: 'Report sent', detail: `The Noyce team has it. You didn't add an email, so we can't reply. To follow up, write to ${SUPPORT_EMAIL}.` };
  if (confirmationSent) return { title: 'Report sent', detail: `The Noyce team has it. Replies go to ${to}, and we sent you a copy there.` };
  return { title: 'Report sent', detail: `The Noyce team has it and will reply to ${to}. The confirmation copy to that address did not go out, so check the address if you expect one.` };
}

/** The draft survives closing Settings until it is sent. */
let saved: Draft | null = null;
export const loadSavedDraft = (): Draft | null => saved;
export const saveDraft = (d: Draft | null): void => { saved = d; };
