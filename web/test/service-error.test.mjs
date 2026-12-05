import test from 'node:test';
import assert from 'node:assert/strict';
import { explainServiceError } from '../app-ui/ui/service-error.ts';

const http = (message, status) => Object.assign(new Error(message), { status });

test('401, 403 and 429 become what, why and recovery', () => {
  assert.match(explainServiceError(http('Unauthorized', 401), 'Slack', 'x').text, /did not accept the saved credentials/);
  assert.match(explainServiceError(http('Forbidden', 403), 'Slack', 'x').text, /missing a permission/);
  const limited = explainServiceError(http('Too many requests', 429), 'Jira', 'x');
  assert.match(limited.text, /Wait a minute/);
  assert.equal(limited.retryable, true);
});

test('timeouts and fetch failures can be retried', () => {
  const timeout = Object.assign(new Error('signal timed out'), { name: 'TimeoutError' });
  assert.equal(explainServiceError(timeout, 'Slack', 'x').retryable, true);
  const offline = explainServiceError(new TypeError('Failed to fetch'), 'Slack', 'x');
  assert.match(offline.text, /Could not reach the Noyce background service/);
  assert.equal(offline.retryable, true);
});

test('a timeout never shows the browser wording "signal timed out"', () => {
  const timeout = Object.assign(new Error('signal timed out'), { name: 'TimeoutError' });
  const out = explainServiceError(timeout, 'The desktop', 'x');
  assert.doesNotMatch(out.text, /signal timed out/i);
  assert.match(out.text, /did not answer in time/);
  assert.match(out.text, /Try again/);
});

test('a TypeError that is not a network failure keeps its own message', () => {
  const out = explainServiceError(new TypeError('Cannot read properties of undefined'), 'Slack', 'fallback');
  assert.equal(out.text, 'Cannot read properties of undefined');
  assert.equal(out.retryable, false);
});

test('full daemon messages pass through untouched', () => {
  assert.equal(explainServiceError(http('Slack token is missing the `groups:read` scope.', 400), 'Slack', 'x').text, 'Slack token is missing the `groups:read` scope.');
});
