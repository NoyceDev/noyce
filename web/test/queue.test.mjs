import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  normalizeNativeQueue,
  sendAllQueued,
  sendNowLabel,
  sendNowReceipt,
} from '../app-ui/ui/queue.ts';

test('Send now never offers to stop work from its label', () => {
  for (const mode of ['interrupt', 'queue', undefined, 'steer', 'background', 'native_queue']) {
    const { label, title } = sendNowLabel(mode);
    assert.equal(label, 'Send now');
    assert.doesNotMatch(title, /\bstop the\b|interrupt/i, String(mode));
  }
});

test('sendNowReceipt follows the delivery receipt, not the stop result', () => {
  assert.deepEqual(sendNowReceipt({ send_now_mode: 'background', delivery: 'delivered', interrupted: false, message: 'Moved the running command to the background and sent.' }),
    { text: 'Moved the running command to the background and sent.', needsInterrupt: false, uncertain: false, delivered: true });
  const queued = sendNowReceipt({ send_now_mode: 'queue', delivery: 'queued', needs_interrupt: true, message: 'Queued for when the agent finishes. Interrupt and send to stop it now.' });
  assert.equal(queued.needsInterrupt, true);
  assert.equal(queued.delivered, false);
  assert.equal(sendNowReceipt({ delivery: 'uncertain', message: 'x' }).uncertain, true);
  // Older desktops: background mode is not described as waiting, interrupt only when it happened.
  assert.equal(sendNowReceipt({ send_now_mode: 'steer' }).text, 'Added to the running turn.');
  assert.equal(sendNowReceipt({ send_now_mode: 'interrupt', interrupted: true }).text, 'Stopped the turn. The message goes next.');
});

test('normalizeNativeQueue handles strings and objects cleanly', () => {
  assert.deepEqual(normalizeNativeQueue(undefined), []);
  assert.deepEqual(normalizeNativeQueue(['  first  ', '', { id: 'n2', text: 'second' }, { text: '  ' }]), [
    { id: 'native-0', text: 'first' },
    { id: 'n2', text: 'second' },
  ]);
});

test('sendAllQueued asks the desktop for one ordered batch and never sends per-item stops', async () => {
  const calls = [];
  const result = await sendAllQueued(async (req, reply) => {
    calls.push([req, reply]);
    return { type: 'send_all_ack', total: 3, remaining: 2, message: 'Sending 3 messages in order, one per turn as the agent finishes each.' };
  }, 's1');
  assert.deepEqual(calls, [[{ type: 'send_all', session_id: 's1' }, 'send_all_ack']]);
  assert.equal(result.remaining, 2);

  const old = [];
  await assert.rejects(sendAllQueued(async (req) => {
    old.push(req.type);
    throw new Error('Unsupported command: send_all');
  }, 's1'), /Update Noyce/);
  assert.deepEqual(old, ['send_all']);
});
