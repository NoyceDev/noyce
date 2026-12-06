import assert from 'node:assert/strict';
import { test } from 'node:test';
import { leftTone, shortModelName } from '../app-ui/ui/format.ts';

test('shortModelName strips redundant brand prefix and date suffix while keeping fixture names', () => {
  assert.equal(shortModelName('Claude Sonnet 4.5'), 'Sonnet 4.5');
  assert.equal(shortModelName('Claude Opus 4'), 'Opus 4');
  assert.equal(shortModelName('claude-sonnet-4-5-20250929'), 'claude-sonnet-4-5');
  assert.equal(shortModelName('GPT-5 Codex'), 'GPT-5 Codex');
  assert.equal(shortModelName('Gemini 2.5 Pro'), 'Gemini 2.5 Pro');
  assert.equal(shortModelName('Claude Code model 1'), 'Claude Code model 1');
  assert.equal(shortModelName(null), '');
  assert.equal(shortModelName('  '), '');
});

test('leftTone flags limits below 30% as warn and below 10% as danger', () => {
  assert.equal(leftTone(null), '');
  assert.equal(leftTone(85), 'ok');
  assert.equal(leftTone(30), 'ok');
  assert.equal(leftTone(29), 'warn');
  assert.equal(leftTone(10), 'warn');
  assert.equal(leftTone(9), 'danger');
  assert.equal(leftTone(0), 'danger');
});
