import assert from 'node:assert/strict';
import test from 'node:test';
import { register } from 'node:module';
register('./ts-resolve-hook.mjs', import.meta.url);

const { isInitialLaunchSeeded, markInitialLaunchSeeded, seedInitialLaunch, shouldHoldNotFound } = await import('../app-ui/screens/new-chat-seed.ts');

test('seedInitialLaunch seeds pending user message and sentAt when launch matches chat', () => {
  const launch = { chatId: 'hosted-1', prompt: 'Build the widget', sentAt: 1700000000000 };
  const seeded = seedInitialLaunch({ id: 'hosted-1', hostedId: undefined }, launch);
  assert.equal(seeded.sentAt, 1700000000000);
  assert.equal(seeded.pending.length, 1);
  assert.equal(seeded.pending[0].role, 'user');
  assert.equal(seeded.pending[0].text, 'Build the widget');
  assert.equal(seeded.pending[0].at, new Date(1700000000000).toISOString());

  const byHosted = seedInitialLaunch({ id: 'native-1', hostedId: 'hosted-1' }, launch);
  assert.equal(byHosted.sentAt, 1700000000000);
  assert.equal(byHosted.pending.length, 1);

  assert.deepEqual(seedInitialLaunch({ id: 'other-1' }, launch), { pending: [], sentAt: null });
  assert.deepEqual(seedInitialLaunch({ id: 'hosted-1' }, null), { pending: [], sentAt: null });
});

test('seedInitialLaunch does not re-seed when chat already has messages or launch was seeded', () => {
  const launch = { chatId: 'hosted-2', prompt: 'Initial prompt', sentAt: 1700000005000 };
  assert.deepEqual(seedInitialLaunch({ id: 'hosted-2' }, launch, { hasMessages: true }), { pending: [], sentAt: null });
  assert.deepEqual(seedInitialLaunch({ id: 'hosted-2' }, launch, { alreadySeeded: true }), { pending: [], sentAt: null });

  assert.equal(isInitialLaunchSeeded(launch), false);
  markInitialLaunchSeeded(launch);
  assert.equal(isInitialLaunchSeeded(launch), true);
  assert.deepEqual(
    seedInitialLaunch({ id: 'hosted-2' }, launch, { alreadySeeded: isInitialLaunchSeeded(launch) }),
    { pending: [], sentAt: null },
  );
  // A newer launch on the same chat id is still distinct.
  assert.equal(isInitialLaunchSeeded({ ...launch, sentAt: launch.sentAt + 1 }), false);
});

test('shouldHoldNotFound prevents not-on-this-computer flash while initial refresh is pending', () => {
  const launch = { chatId: 'hosted-1', prompt: 'Hello', sentAt: 1000 };
  assert.equal(shouldHoldNotFound('hosted-1', launch, 1500), true);
  assert.equal(shouldHoldNotFound('other-1', launch, 1500), false);
  assert.equal(shouldHoldNotFound('hosted-1', launch, 6500), false);
  assert.equal(shouldHoldNotFound('hosted-1', null, 1500), false);
});
