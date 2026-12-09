import test from 'node:test';
import assert from 'node:assert/strict';
import { testConnectSources } from '../csp-test-origins.ts';

test('loopback origins from the harness are allowed, anything else is dropped', () => {
  const env = { REMOTE_TEST_CONNECT_SRC: 'http://127.0.0.1:55421 ws://localhost:58787 https://evil.example http://127.0.0.1.evil.com:80' };
  assert.equal(testConnectSources(env), 'http://127.0.0.1:55421 ws://localhost:58787');
});

test('a Vercel deployment ignores the test setting entirely', () => {
  assert.equal(testConnectSources({ VERCEL: '1', REMOTE_TEST_CONNECT_SRC: 'http://127.0.0.1:55421' }), '');
  assert.equal(testConnectSources({}), '');
});
