import assert from 'node:assert/strict';
import test from 'node:test';
import { register } from 'node:module';
register('./ts-resolve-hook.mjs', import.meta.url);
const { changeResume } = await import('../app-ui/data/resume.ts');
test('arm waits for server acknowledgement and returns durable state', async () => {
  let ack;
  let finished = false;
  const pending = changeResume(() => new Promise((resolve) => { ack = resolve; }), 'c1', true).then((r) => { finished = true; return r; });
  await Promise.resolve();
  assert.equal(finished, false);
  ack({ resume: { state: 'waiting', eligible_after: '2026-12-22T00:00:00Z' } });
  assert.equal((await pending).state, 'waiting');
});
test('arm and cancel preserve server errors and reject missing acknowledgement', async () => {
  for (const enabled of [true, false]) {
    await assert.rejects(changeResume(async () => { throw new Error('Desktop offline'); }, 'c1', enabled), /Desktop offline/);
    await assert.rejects(changeResume(async () => ({}), 'c1', enabled), /confirm/);
  }
});
test('cancel displays only acknowledged cancellation', async () => {
  const result = await changeResume(async (req, reply) => {
    assert.equal(req.enabled, false);
    assert.equal(reply, 'resume_on_reset_ack');
    return { resume: { state: 'cancelled', message: 'Cancelled.' } };
  }, 'c1', false);
  assert.equal(result.state, 'cancelled');
});
