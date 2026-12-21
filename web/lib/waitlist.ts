// Jake waitlist: POST /api/waitlist adds an email address to a Resend contact list and sends one
// confirmation. The launch email goes out later as a Resend broadcast, which carries its own
// unsubscribe link. Kept free of Next.js imports so it can be unit-tested with a mocked fetch.
//
// Rate limit: 5 sign-ups per IP address per 10 minutes, counted in memory per serverless instance.

import { isEmail, rateLimit as reportRateLimit, resetRateLimit as resetReportRateLimit } from './report';

export const FROM = 'Jake from Noyce <jake@noyce.dev>';
export const REPLY_TO = 'support@noyce.dev';
const MAX_BODY_BYTES = 2_000;

export interface Deps {
  env: Record<string, string | undefined>;
  fetch: typeof fetch;
  now?: () => number;
}

const json = (body: unknown, status = 200, headers: Record<string, string> = {}) =>
  Response.json(body, { status, headers: { 'Cache-Control': 'no-store', ...headers } });

function clientIp(request: Request): string {
  const forwarded = request.headers.get('x-forwarded-for')?.split(',')[0]?.trim();
  return forwarded || request.headers.get('x-real-ip') || 'unknown';
}

// Shares the problem-report counter, under its own key per address.
export function resetRateLimit(): void { resetReportRateLimit(); }

export function confirmationEmail(email: string) {
  return {
    from: FROM,
    to: [email],
    reply_to: REPLY_TO,
    subject: "You're on the list for Jake",
    text: [
      "Thanks for joining the waitlist. I'm Jake, the assistant that keeps working when you stop.",
      '',
      "I'll email you once, when I'm out in Noyce. Nothing else, and every email has an unsubscribe link.",
      '',
      'Until then, Noyce itself is free and open source: https://noyce.dev/downloads',
      '',
      'Jake',
      '',
      "You got this because this address joined the waitlist on noyce.dev/jake. If that wasn't you, ignore this email or reply and we'll remove it.",
      '',
    ].join('\n'),
  };
}

async function resend(deps: Deps, key: string, path: string, message: object): Promise<number> {
  try {
    const response = await deps.fetch(`https://api.resend.com${path}`, {
      method: 'POST',
      headers: { Authorization: `Bearer ${key}`, 'Content-Type': 'application/json' },
      body: JSON.stringify(message),
    });
    return response.status;
  } catch {
    return 0;
  }
}

export async function handleWaitlist(request: Request, deps: Deps): Promise<Response> {
  const key = (deps.env.RESEND_CONTACTS_API_KEY || deps.env.RESEND_API_KEY)?.trim();
  if (!key) return json({ error: 'The waitlist is not open yet. Try again later.', code: 'not_configured' }, 503);
  const wait = reportRateLimit(`waitlist:${clientIp(request)}`, (deps.now ?? Date.now)());
  if (wait) return json({ error: 'Too many sign-ups from this network. Try again in a few minutes.', code: 'rate_limited' }, 429, { 'Retry-After': String(wait) });

  const text = await request.text();
  let raw: unknown;
  try { raw = text.length <= MAX_BODY_BYTES ? JSON.parse(text) : null; } catch { raw = null; }
  const body = raw && typeof raw === 'object' && !Array.isArray(raw) ? raw as Record<string, unknown> : null;
  if (!body) return json({ error: 'Something went wrong with the form. Reload the page and try again.', code: 'body' }, 400);
  // Bots fill every field; people never see this one.
  if (typeof body.website === 'string' && body.website !== '') return json({ ok: true });
  const email = typeof body.email === 'string' ? body.email.trim().toLowerCase() : '';
  if (!isEmail(email)) return json({ error: 'That email address does not look right. Check it and try again.', code: 'email' }, 400);

  const segment = deps.env.JAKE_WAITLIST_SEGMENT_ID?.trim();
  const status = await resend(deps, key, '/contacts', { email, unsubscribed: false, ...(segment ? { segments: [{ id: segment }] } : {}) });
  // 409 and 422 mean the address is already a contact: answer the same as a new sign-up, so the form
  // never tells anyone whether an address is on the list.
  const existing = status === 409 || status === 422;
  if (!(status >= 200 && status < 300) && !existing) {
    return json({ error: 'We could not add you right now. Try again in a moment.', code: 'delivery_failed' }, 502);
  }
  if (!existing) await resend(deps, key, '/emails', confirmationEmail(email));
  return json({ ok: true });
}
