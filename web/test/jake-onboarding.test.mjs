import test from 'node:test';
import assert from 'node:assert/strict';
import { MEET_STEPS, NIGHT, STEP_AT, clockAt, leftWords, listed, momentAt, nightOf } from '../app-ui/ui/jake/night.ts';

const text = (night) => night.map((it) => it.text).join(' ');

test('the night tells what the person chose', () => {
  const plain = nightOf({ watches: [], agents: ['Codex'], sends: false });
  assert.match(text(plain), /You text me what is left to do/);
  assert.match(text(plain), /Codex checks it again with fresh eyes/);
  assert.match(text(plain), /I send nothing before you have seen it/);
  const full = nightOf({ watches: ['Linear', 'GitHub'], agents: ['Antigravity', 'Codex'], sends: true });
  assert.match(text(full), /keep an eye on Linear and GitHub/);
  assert.match(text(full), /Antigravity fixes it/);
  assert.match(text(full), /Codex checks what Antigravity did/);
  assert.match(text(full), /I open the pull request/);
  assert.match(text(nightOf({ watches: [], agents: [], sends: false })), /An agent fixes it/);
});

test('every time of the night has its moment, and every step opens within it', () => {
  const night = nightOf({ watches: [], agents: [], sends: false });
  for (let at = 0; at <= NIGHT; at += 5) assert.ok(momentAt(night, at));
  assert.equal(momentAt(night, 0), night[0]);
  assert.equal(momentAt(night, NIGHT), night.at(-1));
  for (const step of MEET_STEPS) assert.ok(STEP_AT[step] >= 0 && STEP_AT[step] <= NIGHT);
  assert.deepEqual([0, 120, 130, NIGHT].map(clockAt), ['10:00 PM', '12:00 AM', '12:10 AM', '8:00 AM']);
  assert.equal(listed(['a', 'b', 'c']), 'a, b and c');
});

test('a limit is a plain number only when it was read as one', () => {
  const headline = (leftPct, basis, stale = false) => ({ headline: { leftPct, basis, stale } });
  assert.equal(leftWords(undefined), 'Limit not known. I start anyway.');
  assert.equal(leftWords(headline(null, 'unknown')), 'Limit not known. I start anyway.');
  assert.equal(leftWords(headline(61.6, 'exact')), '62% of its limit left');
  assert.equal(leftWords(headline(61.6, 'exact', true)), 'About 62% of its limit left');
  assert.equal(leftWords(headline(61.6, 'estimated')), 'About 62% of its limit left');
});
