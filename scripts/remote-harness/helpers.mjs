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
