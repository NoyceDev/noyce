import test from 'node:test';
import assert from 'node:assert/strict';
import { cachedChatBanner, hostOfflineStatus, linkBannerText, linkTone, linkWord } from '../app-ui/ui/link-status.ts';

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
  assert.equal(linkBannerText('offline', 'Laptop', 1, 'remote_off'), 'Laptop Offline (Remote Off)');
});

test('connection banner shows one stepped message while connecting and offline only on real failure', () => {
  assert.equal(linkBannerText('finding', 'Workstation', 1), 'Connecting to Workstation: step 1 of 3');
  assert.equal(linkBannerText('finding', '', 1), 'Connecting to your desktop: step 1 of 3');
  assert.equal(linkBannerText('connecting', 'Workstation', 2), 'Connecting to Workstation: step 2 of 3');
  assert.equal(linkBannerText('connecting', 'Workstation', 3), 'Connecting to Workstation: step 3 of 3');
  assert.equal(
    linkBannerText('approving', 'Workstation', 1),
    'Waiting for Workstation to accept this device. Keep Noyce open on it.',
  );
  assert.equal(
    linkBannerText('offline', 'Workstation', 2, 'Your desktop did not answer.'),
    'Showing the last numbers it shared. Your desktop did not answer.',
  );
  assert.equal(
    linkBannerText('offline', 'Workstation', 2),
    'Your desktop is offline. Showing the last numbers it shared.',
  );
  assert.equal(linkBannerText('ready', 'Workstation', 3), '');
});

test('cached chat banner clearly distinguishes connecting from offline', () => {
  assert.deepEqual(cachedChatBanner('connecting', '2m'), {
    badge: 'Saved copy, as of 2m',
    text: 'Saved copy. Connecting...',
    placeholder: 'Saved copy. Connecting...',
  });
  assert.deepEqual(cachedChatBanner('finding', ''), {
    badge: 'Saved copy',
    text: 'Saved copy. Connecting...',
    placeholder: 'Saved copy. Connecting...',
  });
  assert.deepEqual(cachedChatBanner('offline', '5m'), {
    badge: 'Offline, as of 5m',
    text: 'Read-only while your desktop is off.',
    placeholder: 'Offline, read-only while your desktop is off',
  });
});
