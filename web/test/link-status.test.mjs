import test from 'node:test';
import assert from 'node:assert/strict';
import { hostOfflineStatus, linkBannerText, linkPillWord, linkTone, linkWord } from '../app-ui/ui/link-status.ts';

test('the header dot is green only when the banner is gone', () => {
  assert.equal(linkTone('ready'), 'online');
  for (const s of ['finding', 'approving', 'connecting']) assert.equal(linkTone(s), 'pending', s);
  for (const s of ['offline', 'no-desktop', 'signed-out']) assert.equal(linkTone(s), 'offline', s);
  assert.equal(linkWord('connecting'), 'Connecting');
  assert.equal(linkWord('ready'), 'Connected');
  assert.equal(linkWord('offline', true), 'Offline (Remote Off)');
  // The row shows the name already: the status never repeats it.
  assert.equal(hostOfflineStatus(false), 'Offline (Remote Off)');
  assert.equal(hostOfflineStatus(true), 'Offline');
  assert.equal(linkBannerText('offline', 'Laptop', 'remote_off'), 'Laptop Offline (Remote Off)');
});

test('the pill says one or two words, and the reason only when it is pressed', () => {
  assert.equal(linkPillWord('connecting'), 'Connecting');
  assert.equal(linkPillWord('finding'), 'Connecting');
  assert.equal(linkPillWord('approving'), 'Accept on your computer');
  assert.equal(linkPillWord('offline'), 'Offline');
  assert.equal(linkPillWord('no-desktop'), 'No computer yet');
  assert.equal(linkBannerText('finding', 'Workstation'), 'Connecting to Workstation.');
  assert.equal(linkBannerText('connecting', ''), 'Connecting to your desktop.');
  assert.equal(linkBannerText('approving', 'Workstation'), 'Waiting for Workstation to accept this device. Keep Noyce open on it.');
  assert.equal(linkBannerText('offline', 'Workstation', 'Your desktop did not answer.'), 'Your desktop did not answer.');
  assert.equal(linkBannerText('offline', 'Workstation'), 'Your desktop is offline.');
  assert.equal(linkBannerText('ready', 'Workstation'), '');
});
