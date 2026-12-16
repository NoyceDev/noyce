// Signed, stateless sign-in state and the PKCE verifier check.
// state = base64url(JSON {v:1, p, challenge, port, nonce, exp}) + "." + base64url(HMAC-SHA256(key, first part))

import { createHash, createHmac, randomBytes, timingSafeEqual } from 'node:crypto';

export const STATE_TTL_SECONDS = 10 * 60;
export const MIN_STATE_KEY_LENGTH = 32;

export interface StatePayload {
  v: 1;
  p: string;
  challenge: string;
  port: number;
  nonce: string;
  /** Unix seconds. */
  exp: number;
}

export type StateCheck =
  | { ok: true; state: StatePayload }
  | { ok: false; reason: 'malformed' | 'signature' | 'provider' | 'expired' };

const B64URL = /^[A-Za-z0-9_-]+$/;
/** base64url of a 32-byte SHA-256 digest, no padding. */
const CHALLENGE = /^[A-Za-z0-9_-]{43}$/;
/** RFC 7636 code_verifier: 43 to 128 unreserved characters. */
const VERIFIER = /^[A-Za-z0-9._~-]{43,128}$/;

export function base64url(data: Buffer | string): string {
  return Buffer.from(data).toString('base64url');
}

export function isValidPort(port: unknown): port is number {
  return typeof port === 'number' && Number.isInteger(port) && port >= 1024 && port <= 65535;
}

export function isValidChallenge(challenge: unknown): challenge is string {
  return typeof challenge === 'string' && CHALLENGE.test(challenge);
}

/** The state key from env, or null when it is missing or shorter than 32 characters. */
export function stateKey(env: Record<string, string | undefined>): string | null {
  const key = env.NOYCE_OAUTH_STATE_KEY?.trim() ?? '';
  return key.length >= MIN_STATE_KEY_LENGTH ? key : null;
}

function mac(key: string, body: string): Buffer {
  return createHmac('sha256', key).update(body).digest();
}

export function signState(key: string, fields: { p: string; challenge: string; port: number }, nowMs: number): { state: string; exp: number } {
  const exp = Math.floor(nowMs / 1000) + STATE_TTL_SECONDS;
  const payload: StatePayload = { v: 1, p: fields.p, challenge: fields.challenge, port: fields.port, nonce: base64url(randomBytes(16)), exp };
  const body = base64url(JSON.stringify(payload));
  return { state: `${body}.${base64url(mac(key, body))}`, exp };
}

/** Checks the signature first (in constant time), then the shape, the provider and the expiry. */
export function verifyState(key: string, state: unknown, provider: string, nowMs: number): StateCheck {
  if (typeof state !== 'string' || state.length > 1024) return { ok: false, reason: 'malformed' };
  const parts = state.split('.');
  if (parts.length !== 2 || !B64URL.test(parts[0]) || !B64URL.test(parts[1])) return { ok: false, reason: 'malformed' };
  const given = Buffer.from(parts[1], 'base64url');
  const expected = mac(key, parts[0]);
  if (given.length !== expected.length || !timingSafeEqual(given, expected)) return { ok: false, reason: 'signature' };
  let payload: StatePayload;
  try {
    payload = JSON.parse(Buffer.from(parts[0], 'base64url').toString('utf8'));
  } catch {
    return { ok: false, reason: 'malformed' };
  }
  if (!payload || typeof payload !== 'object' || payload.v !== 1 || typeof payload.p !== 'string' || !isValidChallenge(payload.challenge)
    || !isValidPort(payload.port) || typeof payload.nonce !== 'string' || typeof payload.exp !== 'number') {
    return { ok: false, reason: 'malformed' };
  }
  if (payload.p !== provider) return { ok: false, reason: 'provider' };
  if (Math.floor(nowMs / 1000) >= payload.exp) return { ok: false, reason: 'expired' };
  return { ok: true, state: payload };
}

/** True when base64url(sha256(verifier)) equals the challenge in the state. */
export function verifierMatches(verifier: unknown, challenge: string): boolean {
  if (typeof verifier !== 'string' || !VERIFIER.test(verifier)) return false;
  const digest = Buffer.from(base64url(createHash('sha256').update(verifier).digest()));
  const wanted = Buffer.from(challenge);
  return digest.length === wanted.length && timingSafeEqual(digest, wanted);
}
