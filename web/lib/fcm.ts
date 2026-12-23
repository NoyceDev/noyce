// Firebase Cloud Messaging (HTTP v1) for the Android app (ADR 0066). Server-only.
// FIREBASE_SERVICE_ACCOUNT_JSON holds the service account key; it never reaches a browser or the repo.
import { createSign } from 'node:crypto';

type ServiceAccount = { project_id: string; client_email: string; private_key: string };

/** Subscription rows for the Android app use this endpoint prefix instead of a web push URL. */
export const FCM_ENDPOINT_PREFIX = 'fcm-token:';

/** Accepts an FCM registration token from the app; returns null for anything else. */
export function fcmToken(value: unknown): string | null {
  const token = (value as { fcm_token?: unknown } | null)?.fcm_token;
  return typeof token === 'string' && /^[A-Za-z0-9_:-]{32,4096}$/.test(token) ? token : null;
}

function serviceAccount(): ServiceAccount | null {
  try {
    const parsed = JSON.parse(process.env.FIREBASE_SERVICE_ACCOUNT_JSON || '');
    return parsed.project_id && parsed.client_email && parsed.private_key ? parsed : null;
  } catch {
    return null;
  }
}

export function isFcmConfigured(): boolean {
  return serviceAccount() !== null;
}

let cached: { token: string; expires: number } | null = null;

async function accessToken(account: ServiceAccount): Promise<string> {
  if (cached && cached.expires > Date.now() + 60_000) return cached.token;
  const now = Math.floor(Date.now() / 1000);
  const encode = (value: object) => Buffer.from(JSON.stringify(value)).toString('base64url');
  const unsigned = `${encode({ alg: 'RS256', typ: 'JWT' })}.${encode({ iss: account.client_email, scope: 'https://www.googleapis.com/auth/firebase.messaging', aud: 'https://oauth2.googleapis.com/token', iat: now, exp: now + 3600 })}`;
  const signature = createSign('RSA-SHA256').update(unsigned).sign(account.private_key, 'base64url');
  const response = await fetch('https://oauth2.googleapis.com/token', {
    method: 'POST',
    signal: AbortSignal.timeout(8000),
    headers: { 'Content-Type': 'application/x-www-form-urlencoded' },
    body: new URLSearchParams({ grant_type: 'urn:ietf:params:oauth:grant-type:jwt-bearer', assertion: `${unsigned}.${signature}` }),
  });
  if (!response.ok) throw new Error('Firebase sign-in failed');
  const body = (await response.json()) as { access_token: string; expires_in: number };
  cached = { token: body.access_token, expires: Date.now() + body.expires_in * 1000 };
  return body.access_token;
}

export type FcmResult = 'sent' | 'gone' | 'failed';

/**
 * Sends one notification. `tag` collapses repeats of the same event on the device. With `sealed`
 * the app shows it itself, as only the app can open it.
 */
export async function sendFcm(token: string, message: { title: string; body: string; tag: string; url: string; sealed?: string }): Promise<FcmResult> {
  const account = serviceAccount();
  if (!account) return 'failed';
  try {
    const response = await fetch(`https://fcm.googleapis.com/v1/projects/${account.project_id}/messages:send`, {
      method: 'POST',
      signal: AbortSignal.timeout(8000),
      headers: { 'Content-Type': 'application/json', Authorization: `Bearer ${await accessToken(account)}` },
      body: JSON.stringify({
        message: {
          token,
          ...(message.sealed
            ? { data: { url: message.url, tag: message.tag, title: message.title, body: message.body, sealed: message.sealed } }
            : { notification: { title: message.title, body: message.body }, data: { url: message.url, tag: message.tag } }),
          android: { priority: 'high', ttl: '120s', collapse_key: message.tag.slice(0, 64), ...(message.sealed ? {} : { notification: { tag: message.tag } }) },
        },
      }),
    });
    if (response.ok) return 'sent';
    // Only a token Firebase no longer knows is removed; other errors keep the device.
    const detail = await response.text().catch(() => '');
    return response.status === 404 || detail.includes('UNREGISTERED') ? 'gone' : 'failed';
  } catch {
    return 'failed';
  }
}
