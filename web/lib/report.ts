// "Report a problem": validation, email building and the request handler behind POST /api/report.
// Kept free of Next.js imports so it can be unit-tested with a mocked fetch.
//
// Rate limit: 5 reports per IP address per 10 minutes, counted in memory. Each serverless instance
// keeps its own count, so this stops accidental floods and loops, not a determined attacker; Resend's
// own sending limits are the backstop.

export const MAX_DESCRIPTION_CHARS = 10_000;
export const MAX_ATTACHMENT_BYTES = 512 * 1024;
/** Description plus two attachments plus JSON overhead. */
export const MAX_BODY_BYTES = 1_300_000;
export const RATE_LIMIT = 5;
export const RATE_WINDOW_MS = 10 * 60 * 1000;
export const DEFAULT_INBOX = 'support@noyce.dev';
export const FROM = 'Noyce reports <reports@noyce.dev>';
export const KINDS = { bug: 'Bug', problem: 'Problem', feedback: 'Feedback' } as const;
export type Kind = keyof typeof KINDS;

export interface Report {
  kind: Kind;
  description: string;
  email: string | null;
  appVersion: string;
  logs: string | null;
  deviceDetails: string | null;
}

export class ReportError extends Error {
  constructor(public status: number, public code: string, message: string) { super(message); }
}

export function isEmail(value: string): boolean {
  return value.length <= 254 && /^[^\s@<>,;"']+@[^\s@<>,;"']+\.[^\s@<>,;"']+$/.test(value);
}

function byteLength(text: string): number { return new TextEncoder().encode(text).length; }

function optionalText(value: unknown, field: string, label: string): string | null {
  if (value === undefined || value === null) return null;
  if (typeof value !== 'string') throw new ReportError(400, field, `The ${label} must be text.`);
  if (value.trim() === '') return null;
  if (byteLength(value) > MAX_ATTACHMENT_BYTES) throw new ReportError(413, `${field}_too_large`, `The ${label} are larger than 512 KB. Untick them and send again.`);
  return value;
}

/** Checks the request body. Throws a ReportError whose message says what to fix. */
export function parseReport(raw: unknown): Report {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) throw new ReportError(400, 'body', 'The report was not valid JSON. Update Noyce and send again.');
  const o = raw as Record<string, unknown>;
  if (typeof o.kind !== 'string' || !(o.kind in KINDS)) throw new ReportError(400, 'kind', 'Choose Bug, Problem or Feedback, then send again.');
  if (typeof o.description !== 'string' || o.description.trim() === '') throw new ReportError(400, 'description', 'Describe what happened, then send again.');
  const description = o.description.trim();
  if (description.length > MAX_DESCRIPTION_CHARS) throw new ReportError(400, 'description_too_long', 'The description is longer than 10,000 characters. Shorten it, then send again.');
  let email: string | null = null;
  if (o.email !== undefined && o.email !== null && o.email !== '') {
    if (typeof o.email !== 'string' || !isEmail(o.email.trim())) throw new ReportError(400, 'email', 'That reply email does not look right. Fix it or clear it, then send again.');
    email = o.email.trim();
  }
  const appVersion = typeof o.app_version === 'string' ? o.app_version.replace(/[^\w.+-]/g, '').slice(0, 40) : '';
  return {
    kind: o.kind as Kind,
    description,
    email,
    appVersion: appVersion || 'unknown',
    logs: optionalText(o.logs, 'logs', 'logs'),
    deviceDetails: optionalText(o.device_details, 'device_details', 'device details'),
  };
}

/** One line, no control characters, so a description cannot inject mail headers. */
export function subjectFor(report: Report): string {
  const first = report.description.split(/\r?\n/).find((l) => l.trim()) ?? '';
  const line = first.replace(/[\u0000-\u001f\u007f]+/g, ' ').trim();
  const clipped = line.length > 100 ? `${line.slice(0, 99)}…` : line;
  return `[${KINDS[report.kind]}] ${clipped}`;
}

function toBase64(text: string): string {
  return Buffer.from(text, 'utf8').toString('base64');
}

export function reportEmail(report: Report, inbox: string) {
  const attached = [report.logs ? 'logs' : '', report.deviceDetails ? 'device details' : ''].filter(Boolean);
  const text = [
    `Type: ${KINDS[report.kind]}`,
    `Noyce version: ${report.appVersion}`,
    `Reply email: ${report.email ?? 'none given'}`,
    `Attached: ${attached.length ? attached.join(', ') : 'nothing beyond this message'}`,
    '',
    report.description,
    '',
  ].join('\n');
  const attachments = [
    ...(report.logs ? [{ filename: 'noyce-logs.txt', content: toBase64(report.logs) }] : []),
    ...(report.deviceDetails ? [{ filename: 'noyce-device-details.txt', content: toBase64(report.deviceDetails) }] : []),
  ];
  return {
    from: FROM,
    to: [inbox],
    ...(report.email ? { reply_to: report.email } : {}),
    subject: subjectFor(report),
    text,
    ...(attachments.length ? { attachments } : {}),
  };
}

export function confirmationEmail(report: Report, inbox: string) {
  return {
    from: FROM,
    to: [report.email as string],
    reply_to: inbox,
    subject: 'We got your Noyce report',
    text: [
      'Thanks for the report. We got it and will reply to this address if we need more detail.',
      'You can reply to this email to add anything we should know.',
      '',
      `Type: ${KINDS[report.kind]}`,
      'What you wrote:',
      '',
      report.description,
      '',
      report.logs || report.deviceDetails ? 'You chose to include logs or device details; they are attached to our copy only.' : 'No logs or device details were included.',
      '',
    ].join('\n'),
  };
}

const hits = new Map<string, number[]>();

/** Returns seconds to wait when this address is over the limit, else 0 (and records the hit). */
export function rateLimit(ip: string, now: number): number {
  const recent = (hits.get(ip) ?? []).filter((t) => now - t < RATE_WINDOW_MS);
  if (recent.length >= RATE_LIMIT) {
    hits.set(ip, recent);
    return Math.max(1, Math.ceil((RATE_WINDOW_MS - (now - recent[0])) / 1000));
  }
  recent.push(now);
  hits.set(ip, recent);
  if (hits.size > 5000) for (const [k, v] of hits) if (v.every((t) => now - t >= RATE_WINDOW_MS)) hits.delete(k);
  return 0;
}

export function resetRateLimit(): void { hits.clear(); }

function clientIp(request: Request): string {
  const forwarded = request.headers.get('x-forwarded-for')?.split(',')[0]?.trim();
  return forwarded || request.headers.get('x-real-ip') || 'unknown';
}

const json = (body: unknown, status = 200, headers: Record<string, string> = {}) =>
  Response.json(body, { status, headers: { 'Cache-Control': 'no-store', ...headers } });

export interface Deps {
  env: Record<string, string | undefined>;
  fetch: typeof fetch;
  now?: () => number;
}

async function resend(deps: Deps, key: string, message: object): Promise<{ ok: boolean; id?: string }> {
  try {
    const response = await deps.fetch('https://api.resend.com/emails', {
      method: 'POST',
      headers: { Authorization: `Bearer ${key}`, 'Content-Type': 'application/json' },
      body: JSON.stringify(message),
    });
    if (!response.ok) return { ok: false };
    const body = (await response.json().catch(() => ({}))) as { id?: string };
    return { ok: true, id: body.id };
  } catch {
    return { ok: false };
  }
}

export async function handleReport(request: Request, deps: Deps): Promise<Response> {
  const key = deps.env.RESEND_API_KEY?.trim();
  if (!key) {
    return json({ error: 'Reports are not set up on noyce.dev yet, so nothing was sent. Email support@noyce.dev instead.', code: 'not_configured' }, 503);
  }
  const wait = rateLimit(clientIp(request), (deps.now ?? Date.now)());
  if (wait) {
    return json({ error: `Too many reports from this network. Wait ${Math.ceil(wait / 60)} minutes and send again.`, code: 'rate_limited' }, 429, { 'Retry-After': String(wait) });
  }
  let report: Report;
  try {
    const text = await request.text();
    if (byteLength(text) > MAX_BODY_BYTES) throw new ReportError(413, 'too_large', 'The report is too large. Untick logs or device details and send again.');
    let raw: unknown;
    try { raw = JSON.parse(text); } catch { throw new ReportError(400, 'body', 'The report was not valid JSON. Update Noyce and send again.'); }
    report = parseReport(raw);
  } catch (e) {
    if (e instanceof ReportError) return json({ error: e.message, code: e.code }, e.status);
    throw e;
  }
  const inbox = deps.env.REPORT_INBOX?.trim() || DEFAULT_INBOX;
  const sent = await resend(deps, key, reportEmail(report, inbox));
  if (!sent.ok) {
    return json({ error: 'The report could not be delivered. Send again in a moment.', code: 'delivery_failed' }, 502);
  }
  let confirmation = false;
  if (report.email) confirmation = (await resend(deps, key, confirmationEmail(report, inbox))).ok;
  return json({ ok: true, id: sent.id ?? null, confirmation_sent: confirmation });
}
