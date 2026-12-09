import test from 'node:test';
import assert from 'node:assert/strict';
import { linkTone, linkWord } from '../app-ui/ui/link-status.ts';

test('the header dot is green only when the banner is gone', () => {
  assert.equal(linkTone('ready'), 'online');
  for (const s of ['finding', 'approving', 'connecting']) assert.equal(linkTone(s), 'pending', s);
  for (const s of ['offline', 'no-desktop', 'signed-out']) assert.equal(linkTone(s), 'offline', s);
  assert.equal(linkWord('connecting'), 'Connecting');
  assert.equal(linkWord('ready'), 'Connected');
});
