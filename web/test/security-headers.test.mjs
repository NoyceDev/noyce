// The site's response headers per kind of address, and that no request runs code to set them.
import test from 'node:test';
import assert from 'node:assert/strict';
import { existsSync } from 'node:fs';
import { createRequire } from 'node:module';
import { securityHeaders, testConnectSources } from '../security-headers.mjs';

const require = createRequire(import.meta.url);
// The regex Next writes to its routes manifest for a `source`, which is what the host matches with.
const { buildCustomRoute } = require('next/dist/lib/build-custom-route.js');

/** The headers a path ends up with: every matching rule in order, a later one over an earlier one. */
function headersFor(path, env, dev = false) {
  const sent = {};
  for (const rule of securityHeaders(env, dev)) {
    if (!new RegExp(buildCustomRoute('header', rule).regex).test(path)) continue;
    for (const { key, value } of rule.headers) sent[key] = value;
  }
  return sent;
}

const CSP = "default-src 'self'; script-src 'self' 'unsafe-inline'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob: https:; font-src 'self' data:; connect-src 'self' https://*.supabase.co wss://*.supabase.co wss://relay.noyce.dev; media-src 'self' blob:; worker-src 'self' blob:; manifest-src 'self'; object-src 'none'; base-uri 'self'; form-action 'self' https://*.supabase.co; frame-ancestors 'self'; frame-src 'self'";
const PUBLIC = {
  'Content-Security-Policy': `${CSP}; upgrade-insecure-requests`,
  'X-Content-Type-Options': 'nosniff',
  'X-Frame-Options': 'SAMEORIGIN',
  'Referrer-Policy': 'strict-origin-when-cross-origin',
  'X-DNS-Prefetch-Control': 'off',
  'Permissions-Policy': 'camera=(), microphone=(), geolocation=(), payment=(), usb=(), interest-cohort=()',
  'Strict-Transport-Security': 'max-age=63072000; includeSubDomains; preload',
};
const PRIVATE = { ...PUBLIC, 'X-Robots-Tag': 'noindex, nofollow, noarchive', 'Cache-Control': 'no-store' };
const SECRET = { ...PRIVATE, 'Referrer-Policy': 'no-referrer' };
const vercel = { VERCEL: '1', NODE_ENV: 'production' };

test('the deployed site sends the same headers per kind of address as the middleware did', () => {
  for (const path of ['/', '/docs', '/docs/remote-access', '/downloads', '/changelog/feed.xml', '/robots.txt', '/prices.json', '/sh', '/app', '/ai/summary.json', '/consolex', '/joined', '/no-such-page']) {
    assert.deepEqual(headersFor(path, vercel), PUBLIC, path);
  }
  for (const path of ['/console', '/console/anything', '/auth', '/auth/cli', '/demo', '/api/push/send', '/api/push/vapid-key', '/api/oauth/config', '/api/oauth/github/begin', '/api/report', '/api/account/delete', '/join/more']) {
    assert.deepEqual(headersFor(path, vercel), PRIVATE, path);
  }
});

test('an address that carries a secret sends no referrer', () => {
  assert.deepEqual(headersFor('/join', vercel), SECRET);
  // The handler sets this itself; the fixed header must not say otherwise.
  assert.deepEqual(headersFor('/api/oauth/github/callback', vercel), SECRET);
});

test('build assets and static files keep the headers they had: none, and the diagram worker may reach nothing', () => {
  for (const path of ['/_next/static/chunks/main.js', '/_next/image', '/favicon.ico', '/icons/icon-192.png', '/fonts/inter.woff2', '/vendor/katex.min.css', '/agents/claude.svg', '/downloads/install.sh', '/downloads/latest.json']) {
    assert.deepEqual(headersFor(path, vercel), {}, path);
  }
  assert.deepEqual(headersFor('/vendor/mermaid-worker.js', vercel), { 'Content-Security-Policy': "default-src 'none'" });
});

test('a local production build is served over http: no upgrade of requests and no HSTS', () => {
  const sent = headersFor('/console', { NODE_ENV: 'production' });
  assert.equal(sent['Content-Security-Policy'], CSP);
  assert.equal(sent['Strict-Transport-Security'], undefined);
  assert.equal(sent['Cache-Control'], 'no-store');
});

test('next dev may evaluate scripts and reach its own reload socket', () => {
  const policy = headersFor('/', { NODE_ENV: 'development' }, true)['Content-Security-Policy'];
  assert.match(policy, /script-src 'self' 'unsafe-inline' 'unsafe-eval';/);
  assert.match(policy, /connect-src [^;]* ws:\/\/localhost:\* http:\/\/localhost:\*;/);
  assert.doesNotMatch(headersFor('/', vercel)['Content-Security-Policy'], /unsafe-eval|localhost/);
});

test('loopback origins from the harness are allowed, anything else is dropped', () => {
  const env = { REMOTE_TEST_CONNECT_SRC: 'http://127.0.0.1:55421 ws://localhost:58787 https://evil.example http://127.0.0.1.evil.com:80' };
  assert.equal(testConnectSources(env), 'http://127.0.0.1:55421 ws://localhost:58787');
  assert.match(headersFor('/console', env)['Content-Security-Policy'], /connect-src [^;]*wss:\/\/relay\.noyce\.dev http:\/\/127\.0\.0\.1:55421 ws:\/\/localhost:58787;/);
});

test('a Vercel deployment ignores the test setting entirely', () => {
  assert.equal(testConnectSources({ VERCEL: '1', REMOTE_TEST_CONNECT_SRC: 'http://127.0.0.1:55421' }), '');
  assert.equal(testConnectSources({}), '');
  assert.equal(headersFor('/console', { ...vercel, REMOTE_TEST_CONNECT_SRC: 'http://127.0.0.1:55421' })['Content-Security-Policy'], PUBLIC['Content-Security-Policy']);
});

test('the site has no middleware: it would run on every page, prefetch and API request', () => {
  for (const name of ['middleware.ts', 'middleware.js', 'middleware.mjs', 'src/middleware.ts']) {
    assert.equal(existsSync(new URL(`../${name}`, import.meta.url)), false, `${name}: put fixed headers in security-headers.mjs and per-request checks in the route handler`);
  }
});
