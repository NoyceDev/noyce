import assert from 'node:assert/strict';

export function assertTiming(name, elapsedMs, targetMs) {
  assert(Number.isFinite(targetMs) && targetMs > 0, `${name}: target must be positive`);
  assert(Number.isFinite(elapsedMs) && elapsedMs >= 0, `${name}: invalid elapsed time`);
  assert(elapsedMs <= targetMs, `${name}: ${elapsedMs} ms exceeds ${targetMs} ms`);
}

// Fixture credentials must never be sent to a hosted account service.
export function localService(value) {
  const url = new URL(value);
  assert(['http:', 'https:'].includes(url.protocol), 'Expected HTTP service');
  assert(['localhost', '127.0.0.1', '[::1]'].includes(url.hostname), 'Expected local service');
  assert(!url.username && !url.password, 'Credentials in service URL are forbidden');
  return url;
}

// Replaces every known secret in `text`, longest first, so uploaded logs never carry a token.
export function redact(text, secrets) {
  let out = text;
  for (const secret of [...new Set(secrets)].filter((s) => typeof s === 'string' && s.length >= 8).sort((a, b) => b.length - a.length)) {
    out = out.split(secret).join('[redacted]');
  }
  return out;
}

// Secret strings a harness run holds: the session, the daemon token and the service key.
export function secretsOf(state) {
  const session = state?.session ?? {};
  return [state?.supabaseKey, state?.daemon?.token, session.access_token, session.refresh_token];
}
