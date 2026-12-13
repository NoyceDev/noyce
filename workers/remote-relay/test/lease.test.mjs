import test from 'node:test';
import assert from 'node:assert/strict';
import { applyLease, TTL_MS } from '../fly/lease.mjs';
import worker, { BotLease } from '../src/index.mjs';

const A = 'machine-aaaa';
const B = 'machine-bbbb';

test('one computer holds a lease; takeover hands it over only after the old holder hears', () => {
  let lease;
  const run = (request, now = 1000) => {
    const out = applyLease(lease, request, now);
    if (out.next === null) lease = undefined;
    else if (out.next) lease = out.next;
    return out;
  };
  assert.equal(run({ action: 'renew', holder: A, label: 'sealed-a' }).status, 200);
  const refused = run({ action: 'renew', holder: B, label: 'sealed-b' });
  assert.equal(refused.status, 409);
  assert.equal(refused.body.holder, A);
  assert.equal(refused.body.label, 'sealed-a');
  const taken = run({ action: 'take', holder: B, label: 'sealed-b' });
  assert.equal(taken.body.holder, B);
  assert.equal(taken.body.previous, A, 'B waits until A has stopped');
  const lost = run({ action: 'renew', holder: A, label: 'sealed-a' });
  assert.equal(lost.status, 409);
  assert.equal(lost.body.previous, null, 'A heard it lost, so B may start');
  assert.equal(run({ action: 'read' }).body.holder, B);
  // An expired lease is free again.
  assert.equal(run({ action: 'renew', holder: A, label: 'x' }, 1000 + TTL_MS + 1).status, 200);
  assert.equal(run({ action: 'release', holder: A }, 1000 + TTL_MS + 2).body.holder, null);
  assert.equal(run({ action: 'renew', holder: 'bad id!' }).status, 400);
  assert.equal(run({ action: 'explode', holder: A }).status, 400);
});

test('the worker routes leases to a durable object and refuses other keys', async () => {
  const stored = new Map();
  const box = new BotLease({ storage: { get: async (k) => stored.get(k), put: async (k, v) => stored.set(k, v), delete: async (k) => stored.delete(k) } });
  const env = { BOT_LEASE: { idFromName: (name) => name, get: () => box } };
  const key = 'a'.repeat(64);
  const post = (body) => worker.fetch(new Request(`https://relay.example/lease/${key}`, { method: 'POST', body: JSON.stringify(body) }), env);
  assert.equal((await post({ action: 'renew', holder: A, label: 's' })).status, 200);
  const other = await post({ action: 'renew', holder: B, label: 's' });
  assert.equal(other.status, 409);
  assert.equal((await other.json()).holder, A);
  const bad = await worker.fetch(new Request('https://relay.example/lease/not-a-key', { method: 'POST', body: '{}' }), env);
  assert.equal(bad.status, 404);
});

test('monotonic lease epoch blocks stale-epoch reconnects even after TTL expires and preserves epoch on release', () => {
  let lease;
  const run = (request, now = 1000) => {
    const out = applyLease(lease, request, now);
    if (out.next === null) lease = undefined;
    else if (out.next) lease = out.next;
    return out;
  };

  // Host A claims epoch 1.
  const first = run({ action: 'renew', holder: A, label: 'vm' }, 1000);
  assert.equal(first.status, 200);
  assert.equal(first.body.epoch, 1);

  // Host B takes over -> epoch 2.
  const take1 = run({ action: 'take', holder: B, label: 'laptop' }, 2000);
  assert.equal(take1.status, 200);
  assert.equal(take1.body.epoch, 2);
  assert.equal(take1.body.previous, A);

  // Host B takes again -> epoch 3.
  const take2 = run({ action: 'take', holder: B, label: 'laptop' }, 3000);
  assert.equal(take2.status, 200);
  assert.equal(take2.body.epoch, 3);

  // Stale epoch while lease is still active -> 409 stale_epoch and clears previous when matching holder.
  const staleActive = run({ action: 'renew', holder: A, label: 'vm', epoch: 1 }, 4000);
  assert.equal(staleActive.status, 409);
  assert.equal(staleActive.body.stale_epoch, true);
  assert.equal(staleActive.body.epoch, 3);
  assert.equal(staleActive.body.previous, null);

  // Even after TTL expires, stale epoch from A is rejected!
  const staleExpired = run({ action: 'renew', holder: A, label: 'vm', epoch: 1 }, 4000 + TTL_MS + 100);
  assert.equal(staleExpired.status, 409);
  assert.equal(staleExpired.body.stale_epoch, true);
  assert.equal(staleExpired.body.holder, null);
  assert.equal(staleExpired.body.epoch, 3);

  // Current epoch or fresh claim with matching epoch succeeds and advances cleanly.
  const validRenew = run({ action: 'renew', holder: B, label: 'laptop', epoch: 3 }, 4000 + TTL_MS + 200);
  assert.equal(validRenew.status, 200);
  assert.equal(validRenew.body.epoch, 4);

  // Release clears holder while retaining epoch in tombstone.
  const rel = run({ action: 'release', holder: B }, 4000 + TTL_MS + 300);
  assert.equal(rel.status, 200);
  assert.equal(rel.body.holder, null);
  assert.equal(rel.body.epoch, 4);
  assert.equal(run({ action: 'read' }, 4000 + TTL_MS + 301).body.epoch, 4);

  // Invalid epochs are rejected with 400 bad_epoch.
  assert.equal(run({ action: 'renew', holder: A, epoch: -1 }).status, 400);
  assert.equal(run({ action: 'renew', holder: A, epoch: 'abc' }).status, 400);
  assert.equal(run({ action: 'renew', holder: A, epoch: 1.5 }).status, 400);
  assert.equal(run({ action: 'renew', holder: A, epoch: -1 }).body.error, 'bad_epoch');
});
