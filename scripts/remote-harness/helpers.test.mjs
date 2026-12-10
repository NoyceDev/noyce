import test from 'node:test';
import assert from 'node:assert/strict';
import { assertTiming, localService } from './helpers.mjs';
test('timing budgets reject invalid samples and missed targets', () => {
  assert.doesNotThrow(() => assertTiming('ready', 100, 100));
  for (const value of [101, -1, NaN, Infinity]) assert.throws(() => assertTiming('ready', value, 100));
  assert.throws(() => assertTiming('ready', 1, 0));
});
test('service validation prevents fixture credentials reaching hosted services', () => {
  assert.equal(localService('http://127.0.0.1:54321').hostname, '127.0.0.1');
  for (const url of ['https://example.com', 'http://localhost.example.com', 'http://user:pass@localhost', 'file:///tmp/test']) {
    assert.throws(() => localService(url));
  }
});
test('redact removes every secret from uploaded logs', async () => {
  const { redact, secretsOf } = await import('./helpers.mjs');
  const state = { supabaseKey: 'anon-key-123', daemon: { token: 'daemon-token-xyz' }, session: { access_token: 'access-abcdef', refresh_token: 'short' } };
  const text = 'a anon-key-123 b daemon-token-xyz c access-abcdef d short';
  assert.equal(redact(text, secretsOf(state)), 'a [redacted] b [redacted] c [redacted] d short');
});
