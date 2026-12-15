// The stateless sign-in service behind /api/oauth/*. It stores nothing: the desktop holds the PKCE
// verifier, the signed state carries the rest, and the client secrets stay in this server's env.
// Kept free of Next.js imports so it can be unit-tested with a mocked fetch.
//
// Rate limit: RATE_LIMIT requests per IP address per minute, counted in memory. Each serverless
// instance keeps its own count, so this is best effort: it stops loops and casual floods, not a
// determined attacker. The providers' own limits are the backstop.
//
// Logging: one line per request with the provider, the operation and the outcome code. Codes,
// tokens, verifiers, state and secrets are never logged.

import { credentialsFor, JIRA_RESOURCES_URL, PROVIDER_IDS, providerFor, type Credentials, type Provider } from './providers';
import { isValidChallenge, isValidPort, signState, stateKey, verifierMatches, verifyState } from './state';

export const MAX_BODY_BYTES = 8 * 1024;
export const UPSTREAM_TIMEOUT_MS = 10_000;
export const RATE_LIMIT = 30;
export const RATE_WINDOW_MS = 60 * 1000;
export const DEFAULT_PUBLIC_ORIGIN = 'https://noyce.dev';

export interface Deps {
  env: Record<string, string | undefined>;
  fetch: typeof fetch;
  now?: () => number;
  log?: (line: string) => void;
}

export interface NormalizedToken {
  v: 1;
  access_token: string;
  refresh_token?: string;
  expires_in?: number;
  refresh_expires_in?: number;
  scope?: string;
  token_type: string;
  accessible_resources?: unknown[];
}

class BrokerError extends Error {
  constructor(public status: number, public code: string, message: string, public headers: Record<string, string> = {}) { super(message); }
}

const json = (body: unknown, status = 200, headers: Record<string, string> = {}) =>
  Response.json(body, { status, headers: { 'Cache-Control': 'no-store', ...headers } });

const errorJson = (e: BrokerError) => json({ v: 1, error: e.code, error_description: e.message }, e.status, e.headers);

// ---------------------------------------------------------------- rate limit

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

function checkRate(request: Request, deps: Deps): void {
  const wait = rateLimit(clientIp(request), now(deps));
  if (wait) throw new BrokerError(429, 'rate_limited', `Too many sign-in requests from this network. Wait ${wait} seconds and try again.`, { 'Retry-After': String(wait) });
}

// ---------------------------------------------------------------- helpers

const now = (deps: Deps) => (deps.now ?? Date.now)();

function log(deps: Deps, provider: string, op: string, outcome: string): void {
  (deps.log ?? ((line: string) => console.info(line)))(`oauth ${provider} ${op} ${outcome}`);
}

export function publicOrigin(env: Record<string, string | undefined>): string {
  const raw = env.NOYCE_OAUTH_PUBLIC_ORIGIN?.trim();
  if (!raw) return DEFAULT_PUBLIC_ORIGIN;
  try {
    const url = new URL(raw);
    if (url.protocol === 'https:' || url.protocol === 'http:') return url.origin;
  } catch { /* fall through */ }
  return DEFAULT_PUBLIC_ORIGIN;
}

export function redirectUri(provider: Provider, env: Record<string, string | undefined>): string {
  return `${publicOrigin(env)}/api/oauth/${provider.id}/callback`;
}

function requireProvider(id: string): Provider {
  const provider = providerFor(id);
  if (!provider) throw new BrokerError(404, 'unknown_provider', `Sign-in for "${id.slice(0, 40)}" is not offered. Use github, gitlab, linear, jira or bitbucket.`);
  return provider;
}

function requireCredentials(provider: Provider, deps: Deps): Credentials {
  const creds = credentialsFor(provider, deps.env);
  if (!creds) throw new BrokerError(503, 'not_configured', `${provider.name} sign-in through noyce.dev is not set up. Use the other sign-in option in Noyce.`);
  return creds;
}

function requireStateKey(provider: Provider, deps: Deps): string {
  const key = stateKey(deps.env);
  if (!key) throw new BrokerError(503, 'not_configured', `${provider.name} sign-in through noyce.dev is not set up. Use the other sign-in option in Noyce.`);
  return key;
}

/** Reads a JSON object body of at most MAX_BODY_BYTES. Only application/json is accepted. */
async function readJson(request: Request): Promise<Record<string, unknown>> {
  const type = request.headers.get('content-type')?.split(';')[0]?.trim().toLowerCase();
  if (type !== 'application/json') throw new BrokerError(415, 'unsupported_media_type', 'Send the request as application/json.');
  const declared = Number(request.headers.get('content-length'));
  if (Number.isFinite(declared) && declared > MAX_BODY_BYTES) throw new BrokerError(413, 'body_too_large', 'The request body is larger than 8 KiB.');
  const chunks: Uint8Array[] = [];
  let size = 0;
  if (request.body) {
    const reader = request.body.getReader();
    for (;;) {
      const { done, value } = await reader.read();
      if (done) break;
      size += value.byteLength;
      if (size > MAX_BODY_BYTES) {
        await reader.cancel().catch(() => undefined);
        throw new BrokerError(413, 'body_too_large', 'The request body is larger than 8 KiB.');
      }
      chunks.push(value);
    }
  }
  let raw: unknown;
  try {
    raw = JSON.parse(Buffer.concat(chunks).toString('utf8'));
  } catch {
    throw new BrokerError(400, 'invalid_request', 'The request body is not valid JSON.');
  }
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) throw new BrokerError(400, 'invalid_request', 'The request body must be a JSON object.');
  return raw as Record<string, unknown>;
}

function stringField(body: Record<string, unknown>, field: string, max: number): string {
  const value = body[field];
  if (typeof value !== 'string' || value.length === 0 || value.length > max) throw new BrokerError(400, 'invalid_request', `"${field}" is missing or not valid.`);
  return value;
}

const SCOPE = /^[A-Za-z0-9_:.\/-]{1,100}$/;

function scopesFrom(body: Record<string, unknown>, provider: Provider): string[] {
  if (body.scopes === undefined || body.scopes === null) return provider.defaultScopes;
  if (!Array.isArray(body.scopes) || body.scopes.length > 30 || !body.scopes.every((s) => typeof s === 'string' && SCOPE.test(s))) {
    throw new BrokerError(400, 'invalid_request', '"scopes" must be a list of scope names.');
  }
  return body.scopes as string[];
}

function stateError(reason: string): BrokerError {
  if (reason === 'expired') return new BrokerError(400, 'state_expired', 'This sign-in took longer than 10 minutes. Start it again from Noyce.');
  if (reason === 'provider') return new BrokerError(400, 'invalid_state', 'This sign-in was started for a different provider. Start it again from Noyce.');
  return new BrokerError(400, 'invalid_state', 'The sign-in state is not valid. Start it again from Noyce.');
}

function basic(creds: Credentials): string {
  return `Basic ${Buffer.from(`${creds.clientId}:${creds.clientSecret ?? ''}`).toString('base64')}`;
}

/** fetch with a 10 s timeout. Network failures and timeouts become BrokerErrors. */
async function upstream(deps: Deps, url: string, init: RequestInit): Promise<Response> {
  try {
    return await deps.fetch(url, { ...init, redirect: 'error', signal: AbortSignal.timeout(UPSTREAM_TIMEOUT_MS) });
  } catch (e) {
    const name = (e as { name?: string } | null)?.name;
    if (name === 'TimeoutError' || name === 'AbortError') throw new BrokerError(504, 'upstream_timeout', 'The provider did not answer within 10 seconds. Try again.');
    throw new BrokerError(502, 'upstream_unreachable', 'The provider could not be reached. Try again.');
  }
}

async function bodyOf(response: Response): Promise<Record<string, unknown>> {
  const text = await response.text().catch(() => '');
  try {
    const parsed = JSON.parse(text);
    return parsed && typeof parsed === 'object' && !Array.isArray(parsed) ? parsed : {};
  } catch {
    // Some providers answer errors as a form-encoded body.
    const form = new URLSearchParams(text);
    return form.has('error') ? Object.fromEntries(form) : {};
  }
}

const GRANT_ERRORS = new Set(['invalid_grant', 'bad_verification_code', 'bad_refresh_token', 'expired_token']);
const CLIENT_ERRORS = new Set(['invalid_client', 'incorrect_client_credentials', 'unauthorized_client', 'redirect_uri_mismatch', 'unsupported_grant_type']);

function cleanText(value: unknown): string {
  return typeof value === 'string' ? value.replace(/[\u0000-\u001f\u007f]+/g, ' ').trim().slice(0, 300) : '';
}

/** Maps a provider error to the broker's error shape and a fitting HTTP status. */
export function mapProviderError(status: number, body: Record<string, unknown>, provider: Provider): BrokerError {
  const raw = typeof body.error === 'string' ? body.error : '';
  const detail = cleanText(body.error_description);
  if (GRANT_ERRORS.has(raw)) {
    return new BrokerError(400, 'invalid_grant', `${provider.name} rejected the code or refresh token (invalid_grant): it is expired, already used or revoked. Sign in again.${detail ? ` ${provider.name} said: ${detail}` : ''}`);
  }
  if (CLIENT_ERRORS.has(raw)) {
    return new BrokerError(502, 'invalid_client', `${provider.name} rejected the noyce.dev app credentials (${raw}). This is a server setup problem; use the other sign-in option in Noyce for now.`);
  }
  if (raw === 'invalid_scope') return new BrokerError(400, 'invalid_scope', `${provider.name} refused the requested scopes.${detail ? ` ${detail}` : ''}`);
  if (raw === 'invalid_request') return new BrokerError(400, 'invalid_request', `${provider.name} refused the request.${detail ? ` ${detail}` : ''}`);
  if (status === 429) return new BrokerError(503, 'upstream_rate_limited', `${provider.name} is limiting requests right now. Try again in a minute.`);
  return new BrokerError(502, 'upstream_error', `${provider.name} answered with an error (${raw ? raw.slice(0, 60) : `HTTP ${status}`}). Try again.`);
}

function positiveInt(value: unknown): number | undefined {
  const n = typeof value === 'string' && value.trim() !== '' ? Number(value) : value;
  return typeof n === 'number' && Number.isFinite(n) && n > 0 ? Math.floor(n) : undefined;
}

/** Normalizes a provider token answer to {v:1, access_token, refresh_token?, expires_in?, refresh_expires_in?, scope?, token_type}. */
export function normalizeToken(body: Record<string, unknown>): NormalizedToken | null {
  if (typeof body.access_token !== 'string' || !body.access_token) return null;
  const token: NormalizedToken = { v: 1, access_token: body.access_token, token_type: typeof body.token_type === 'string' && body.token_type ? body.token_type.toLowerCase() : 'bearer' };
  if (typeof body.refresh_token === 'string' && body.refresh_token) token.refresh_token = body.refresh_token;
  const expires = positiveInt(body.expires_in);
  if (expires !== undefined) token.expires_in = expires;
  const refreshExpires = positiveInt(body.refresh_token_expires_in ?? body.refresh_expires_in);
  if (refreshExpires !== undefined) token.refresh_expires_in = refreshExpires;
  const scope = typeof body.scope === 'string' ? body.scope : typeof body.scopes === 'string' ? body.scopes : undefined;
  if (scope) token.scope = scope;
  return token;
}

/** Builds the token request for a grant, in the provider's auth style. */
export function tokenRequest(provider: Provider, creds: Credentials, grant: Record<string, string>): { url: string; init: RequestInit } {
  const headers: Record<string, string> = { ...provider.tokenHeaders };
  const fields: Record<string, string> = { ...grant };
  if (provider.tokenAuth === 'basic-form') {
    headers.Authorization = basic(creds);
  } else {
    fields.client_id = creds.clientId;
    if (creds.clientSecret) fields.client_secret = creds.clientSecret;
  }
  let body: string;
  if (provider.tokenAuth === 'json') {
    headers['Content-Type'] = 'application/json';
    body = JSON.stringify(fields);
  } else {
    headers['Content-Type'] = 'application/x-www-form-urlencoded';
    body = new URLSearchParams(fields).toString();
  }
  return { url: provider.tokenUrl, init: { method: 'POST', headers, body } };
}

async function exchange(provider: Provider, creds: Credentials, grant: Record<string, string>, deps: Deps): Promise<NormalizedToken> {
  const { url, init } = tokenRequest(provider, creds, grant);
  const response = await upstream(deps, url, init);
  const body = await bodyOf(response);
  // GitHub answers some errors with HTTP 200 and an error field.
  if (!response.ok || typeof body.error === 'string') throw mapProviderError(response.status, body, provider);
  const token = normalizeToken(body);
  if (!token) throw new BrokerError(502, 'upstream_error', `${provider.name} did not return an access token. Try again.`);
  return token;
}

/** Jira: the sites the token can reach. Omitted from the answer when the lookup fails; the desktop can fetch it itself. */
async function accessibleResources(token: string, deps: Deps): Promise<unknown[] | undefined> {
  try {
    const response = await upstream(deps, JIRA_RESOURCES_URL, { method: 'GET', headers: { Authorization: `Bearer ${token}`, Accept: 'application/json' } });
    if (!response.ok) return undefined;
    const list = await response.json().catch(() => null);
    if (!Array.isArray(list)) return undefined;
    return list.filter((r) => r && typeof r === 'object').map((r) => ({ id: r.id, url: r.url, name: r.name, scopes: r.scopes, avatarUrl: r.avatarUrl }));
  } catch {
    return undefined;
  }
}

async function run(op: string, providerId: string, deps: Deps, work: () => Promise<Response>): Promise<Response> {
  try {
    const response = await work();
    log(deps, providerId, op, String(response.status));
    return response;
  } catch (e) {
    if (e instanceof BrokerError) {
      log(deps, providerId, op, `${e.status} ${e.code}`);
      return errorJson(e);
    }
    log(deps, providerId, op, '500 internal');
    return json({ v: 1, error: 'internal', error_description: 'The sign-in service failed. Try again.' }, 500);
  }
}

const safeId = (id: string) => (/^[a-z]{1,20}$/.test(id) ? id : 'unknown');

// ---------------------------------------------------------------- handlers

/** POST /api/oauth/{p}/begin with {challenge, port, scopes?} -> {v:1, authorize_url, state, expires_at}. */
export function handleBegin(request: Request, providerId: string, deps: Deps): Promise<Response> {
  return run('begin', safeId(providerId), deps, async () => {
    checkRate(request, deps);
    const provider = requireProvider(providerId);
    const body = await readJson(request);
    const creds = requireCredentials(provider, deps);
    const key = requireStateKey(provider, deps);
    if (!isValidChallenge(body.challenge)) throw new BrokerError(400, 'invalid_request', '"challenge" must be the base64url SHA-256 of the verifier (43 characters).');
    if (!isValidPort(body.port)) throw new BrokerError(400, 'invalid_request', '"port" must be a whole number from 1024 to 65535.');
    const scopes = scopesFrom(body, provider);
    const { state, exp } = signState(key, { p: provider.id, challenge: body.challenge, port: body.port }, now(deps));
    const url = new URL(provider.authorizeUrl);
    const params: Record<string, string> = {
      client_id: creds.clientId,
      redirect_uri: redirectUri(provider, deps.env),
      response_type: 'code',
      state,
      ...provider.authorizeExtra,
    };
    if (provider.scopeParam && scopes.length) params.scope = scopes.join(provider.scopeSeparator);
    if (provider.pkce) {
      params.code_challenge = body.challenge;
      params.code_challenge_method = 'S256';
    }
    for (const [k, v] of Object.entries(params)) url.searchParams.set(k, v);
    return json({ v: 1, authorize_url: url.toString(), state, expires_at: exp });
  });
}

const escapeHtml = (text: string) => text.replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`);

/** The short page shown when the callback cannot be trusted. It never redirects. */
export function errorPage(title: string, message: string, status = 400): Response {
  const html = `<!DOCTYPE html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><meta name="robots" content="noindex"><title>${escapeHtml(title)} | Noyce</title>`
    + '<style>body{font:16px/1.5 system-ui,sans-serif;max-width:32rem;margin:15vh auto;padding:0 1.5rem;color:#1d1d1f}h1{font-size:1.3rem}@media(prefers-color-scheme:dark){body{background:#111;color:#eee}}</style></head>'
    + `<body><h1>${escapeHtml(title)}</h1><p>${escapeHtml(message)}</p><p>You can close this tab.</p></body></html>`;
  return new Response(html, { status, headers: { 'Content-Type': 'text/html; charset=utf-8', 'Cache-Control': 'no-store', 'Referrer-Policy': 'no-referrer' } });
}

/** GET /api/oauth/{p}/callback?code&state (or ?error&error_description&state) -> 302 to the desktop's loopback listener. */
export async function handleCallback(request: Request, providerId: string, deps: Deps): Promise<Response> {
  const id = safeId(providerId);
  const fail = (outcome: string, title: string, message: string, status = 400) => {
    log(deps, id, 'callback', `${status} ${outcome}`);
    return errorPage(title, message, status);
  };
  const wait = rateLimit(clientIp(request), now(deps));
  if (wait) return fail('rate_limited', 'Too many sign-in attempts', `Wait ${wait} seconds, then start the sign-in again from Noyce.`, 429);
  const provider = providerFor(providerId);
  if (!provider) return fail('unknown_provider', 'Sign-in not offered', 'This sign-in link is not for a provider Noyce supports. Start the sign-in again from Noyce.', 404);
  const key = stateKey(deps.env);
  if (!key) return fail('not_configured', 'Sign-in not set up', `${provider.name} sign-in through noyce.dev is not set up. Use the other sign-in option in Noyce.`, 503);
  const params = new URL(request.url).searchParams;
  const check = verifyState(key, params.get('state'), provider.id, now(deps));
  if (!check.ok) {
    return check.reason === 'expired'
      ? fail('state_expired', 'Sign-in expired', 'This sign-in took longer than 10 minutes. Go back to Noyce and start it again.')
      : fail('invalid_state', 'Sign-in link not valid', 'This sign-in link is not valid. Go back to Noyce and start the sign-in again.');
  }
  const target = new URL(`http://127.0.0.1:${check.state.port}/oauth/${provider.id}/finish`);
  const error = params.get('error');
  const code = params.get('code');
  if (error) {
    target.searchParams.set('error', cleanText(error).slice(0, 100) || 'access_denied');
    const description = cleanText(params.get('error_description'));
    if (description) target.searchParams.set('error_description', description);
  } else if (code && code.length <= 2048) {
    target.searchParams.set('code', code);
  } else {
    return fail('missing_code', 'Sign-in incomplete', `${provider.name} did not send a sign-in code. Go back to Noyce and start the sign-in again.`);
  }
  target.searchParams.set('state', params.get('state') as string);
  log(deps, id, 'callback', error ? '302 provider_error' : '302');
  return new Response(null, { status: 302, headers: { Location: target.toString(), 'Cache-Control': 'no-store', 'Referrer-Policy': 'no-referrer' } });
}

/** POST /api/oauth/{p}/token with {code, state, verifier} -> normalized token (plus accessible_resources for Jira). */
export function handleToken(request: Request, providerId: string, deps: Deps): Promise<Response> {
  return run('token', safeId(providerId), deps, async () => {
    checkRate(request, deps);
    const provider = requireProvider(providerId);
    const body = await readJson(request);
    const creds = requireCredentials(provider, deps);
    const key = requireStateKey(provider, deps);
    const code = stringField(body, 'code', 2048);
    const check = verifyState(key, body.state, provider.id, now(deps));
    if (!check.ok) throw stateError(check.reason);
    if (!verifierMatches(body.verifier, check.state.challenge)) throw new BrokerError(400, 'invalid_verifier', 'The verifier does not match this sign-in. Start it again from Noyce.');
    const grant: Record<string, string> = { grant_type: 'authorization_code', code, redirect_uri: redirectUri(provider, deps.env) };
    if (provider.pkce) grant.code_verifier = body.verifier as string;
    const token = await exchange(provider, creds, grant, deps);
    if (provider.id === 'jira') {
      const resources = await accessibleResources(token.access_token, deps);
      if (resources) token.accessible_resources = resources;
    }
    return json(token);
  });
}

/** POST /api/oauth/{p}/refresh with {refresh_token} -> normalized token. */
export function handleRefresh(request: Request, providerId: string, deps: Deps): Promise<Response> {
  return run('refresh', safeId(providerId), deps, async () => {
    checkRate(request, deps);
    const provider = requireProvider(providerId);
    const body = await readJson(request);
    const creds = requireCredentials(provider, deps);
    const refreshToken = stringField(body, 'refresh_token', 4096);
    const grant: Record<string, string> = { grant_type: 'refresh_token', refresh_token: refreshToken };
    // GitLab's refresh example carries the same redirect_uri as the original grant.
    if (provider.id === 'gitlab') grant.redirect_uri = redirectUri(provider, deps.env);
    return json(await exchange(provider, creds, grant, deps));
  });
}

/** POST /api/oauth/{p}/revoke with {token} -> {v:1, revoked:true}. 501 where the provider has no revoke endpoint. */
export function handleRevoke(request: Request, providerId: string, deps: Deps): Promise<Response> {
  return run('revoke', safeId(providerId), deps, async () => {
    checkRate(request, deps);
    const provider = requireProvider(providerId);
    const body = await readJson(request);
    const token = stringField(body, 'token', 4096);
    if (!provider.revoke || !provider.revokeUrl) {
      throw new BrokerError(501, 'revoke_not_supported', `${provider.name} has no revoke endpoint. Remove Noyce from the apps list in your ${provider.name} account settings.`);
    }
    const creds = requireCredentials(provider, deps);
    let response: Response;
    if (provider.revoke === 'github') {
      const url = provider.revokeUrl.replace('{client_id}', encodeURIComponent(creds.clientId));
      response = await upstream(deps, url, {
        method: 'DELETE',
        headers: { Authorization: basic(creds), Accept: 'application/vnd.github+json', 'X-GitHub-Api-Version': '2022-11-28', 'Content-Type': 'application/json' },
        body: JSON.stringify({ access_token: token }),
      });
      // 404 means the token is already gone, which is what the caller wants.
      if (response.status === 404) return json({ v: 1, revoked: true });
    } else {
      const fields: Record<string, string> = { token, client_id: creds.clientId };
      if (creds.clientSecret) fields.client_secret = creds.clientSecret;
      response = await upstream(deps, provider.revokeUrl, {
        method: 'POST',
        headers: { 'Content-Type': 'application/x-www-form-urlencoded', Accept: 'application/json' },
        body: new URLSearchParams(fields).toString(),
      });
    }
    if (!response.ok) throw mapProviderError(response.status, await bodyOf(response), provider);
    return json({ v: 1, revoked: true });
  });
}

/** GET /api/oauth/config -> {v:1, providers: {github: bool, ...}}. A provider is true when its app credentials and the state key are set. */
export function handleConfig(deps: Deps): Response {
  const keyOk = stateKey(deps.env) !== null;
  const providers: Record<string, boolean> = {};
  for (const id of PROVIDER_IDS) {
    const provider = providerFor(id) as Provider;
    providers[id] = keyOk && credentialsFor(provider, deps.env) !== null;
  }
  return json({ v: 1, providers });
}
