import assert from 'node:assert/strict';
import { test } from 'node:test';
import { SETUP_COMMAND, savedLabel, statusLabel, testLine, tokenProblem, when } from '../app-ui/ui/claude-token.ts';

const base = { configured: true, hint: 'wxyz', enabled: true, in_use: true, last_test: null, failing: null, macos: false };

test('the saved hint shows only the last four characters', () => {
  assert.equal(savedLabel({ configured: true, hint: 'wxyz' }), 'Saved, ends in …wxyz');
  assert.equal(savedLabel({ configured: true, hint: null }), 'Saved');
  assert.equal(savedLabel({ configured: false, hint: null }), 'No token saved');
});

test('the status says whether runs use the token', () => {
  assert.deepEqual(statusLabel({ ...base, configured: false, hint: null }), { text: 'Not set up', tone: '' });
  assert.deepEqual(statusLabel(base), { text: 'In use', tone: 'ok' });
  assert.deepEqual(statusLabel({ ...base, enabled: false, in_use: false }), { text: 'Off', tone: '' });
  assert.deepEqual(statusLabel({ ...base, in_use: false, failing: { reason: 'r', at: '2026-12-05T10:00:00Z' } }), { text: 'Not working', tone: 'warn' });
});

test('test results read as a sentence with when it ran', () => {
  const at = '2026-12-05T10:00:00Z';
  const failed = testLine({ ok: false, outcome: 'rejected', message: 'This token was rejected. Run claude setup-token again and paste the new token.', at }, 'en-GB');
  assert.match(failed, /^Test failed .+\. This token was rejected\. Run claude setup-token again and paste the new token\.$/);
  assert.match(testLine({ ok: true, outcome: 'works', message: 'The token works.', at }, 'en-GB'), /^Test passed /);
  assert.equal(when('not a date'), 'not a date');
});

test('a pasted value is checked before it is sent', () => {
  assert.match(tokenProblem('   '), new RegExp(SETUP_COMMAND));
  assert.match(tokenProblem('abc def ghi jkl mno pqr stu'), /one line/);
  assert.match(tokenProblem('short'), /too short/);
  assert.equal(tokenProblem(['fake', 'oat', 'token', 'for', 'tests', 'only'].join('_')), '');
});

test('the section copy follows the writing rules', async () => {
  const { readFile } = await import('node:fs/promises');
  const source = await readFile(new URL('../app-ui/screens/ClaudeTokenSettings.tsx', import.meta.url), 'utf8')
    + await readFile(new URL('../app-ui/ui/claude-token.ts', import.meta.url), 'utf8');
  assert.ok(!source.includes('—'), 'no em dashes');
  assert.ok(!/coming soon/i.test(source), 'never "coming soon"');
  assert.ok(source.includes('Use a long-lived Claude token for every Claude run in Noyce'));
  assert.ok(source.includes('Long-lived tokens for other agents'));
  assert.ok(source.includes('other_providers'));
});
