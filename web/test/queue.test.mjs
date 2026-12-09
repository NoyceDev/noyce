import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  normalizeNativeQueue,
  sendAllQueued,
  sendNowLabel,
} from '../app-ui/ui/queue.ts';

test('sendNowLabel uses Interrupt and send when host mode is interrupt', () => {
  assert.deepEqual(sendNowLabel('interrupt'), {
    label: 'Interrupt and send',
    title: 'Interrupt the current turn and send this now',
  });
  assert.deepEqual(sendNowLabel('steer'), {
    label: 'Send now',
    title: 'Send this message now',
  });
  assert.deepEqual(sendNowLabel(undefined), {
    label: 'Send now',
    title: 'Stop the current turn and send this next',
  });
});

test('normalizeNativeQueue handles strings and objects cleanly', () => {
  assert.deepEqual(normalizeNativeQueue(undefined), []);
  assert.deepEqual(normalizeNativeQueue(['  first  ', '', { id: 'n2', text: 'second' }, { text: '  ' }]), [
    { id: 'native-0', text: 'first' },
    { id: 'n2', text: 'second' },
  ]);
});

test('sendAllQueued calls send_all when supported and falls back to sequential send_now', async () => {
  const calls = [];
  await sendAllQueued(
    async (req, reply) => {
      calls.push([req, reply]);
      return { type: 'send_all_ack', sent: 2 };
    },
    's1',
    [{ id: 'q1' }, { id: 'q2' }],
  );
  assert.deepEqual(calls, [[{ type: 'send_all', session_id: 's1' }, 'send_all_ack']]);

  const fallbackCalls = [];
  await sendAllQueued(
    async (req, reply) => {
      fallbackCalls.push([req, reply]);
      if (req.type === 'send_all') throw new Error('Unsupported command: send_all');
      return { type: 'send_now_ack' };
    },
    's1',
    [{ id: 'q1' }, { id: 'q2' }],
  );
  assert.deepEqual(fallbackCalls, [
    [{ type: 'send_all', session_id: 's1' }, 'send_all_ack'],
    [{ type: 'send_now', session_id: 's1', id: 'q1' }, 'send_now_ack'],
    [{ type: 'send_now', session_id: 's1', id: 'q2' }, 'send_now_ack'],
  ]);
});
