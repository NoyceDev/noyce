import test from 'node:test';
import assert from 'node:assert/strict';
import { fcmToken, isFcmConfigured, sendFcm } from '../lib/fcm.ts';

test('accepts only plausible FCM registration tokens', () => {
  const token = 'dQw4w9WgXcQ:APA91bH' + 'a'.repeat(140);
  assert.equal(fcmToken({ fcm_token: token }), token);
  assert.equal(fcmToken({ fcm_token: 'short' }), null);
  assert.equal(fcmToken({ fcm_token: 'has spaces and <html>'.repeat(5) }), null);
  assert.equal(fcmToken({ endpoint: 'https://fcm.googleapis.com/x' }), null);
  assert.equal(fcmToken(null), null);
});

test('without a service account nothing is sent', async () => {
  delete process.env.FIREBASE_SERVICE_ACCOUNT_JSON;
  assert.equal(isFcmConfigured(), false);
  assert.equal(await sendFcm('t'.repeat(40), { title: 't', body: 'b', tag: 'x', url: '/remote' }), 'failed');
});
