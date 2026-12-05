import assert from 'node:assert/strict';
import test from 'node:test';
import { register } from 'node:module';

register('./ts-resolve-hook.mjs', import.meta.url);
const { LocalSource, timedOutMessage } = await import(new URL('../app-ui/data/local.ts', import.meta.url));

const realFetch = globalThis.fetch;

function failingFetch(name) {
  return async () => {
    throw new DOMException('signal timed out', name);
  };
}

test('a timed-out read says what happened and how to recover, not "signal timed out"', async (t) => {
  t.after(() => { globalThis.fetch = realFetch; });
  globalThis.fetch = failingFetch('TimeoutError');
  const source = new LocalSource();
  await assert.rejects(source.limits(), (error) => {
    assert.equal(error.message, timedOutMessage(15000));
    assert.equal(error.code, 'timeout');
    assert.doesNotMatch(error.message, /signal timed out/i);
    assert.match(error.message, /more than 15 seconds/);
    assert.match(error.message, /restart Noyce/);
    return true;
  });
});

test('an aborted write uses the same plain message with its own 60 second limit', async (t) => {
  t.after(() => { globalThis.fetch = realFetch; });
  globalThis.fetch = failingFetch('AbortError');
  const source = new LocalSource();
  await assert.rejects(source.desktop.post('settings', {}), (error) => {
    assert.equal(error.message, timedOutMessage(60000));
    assert.match(error.message, /more than 60 seconds/);
    return true;
  });
});

test('the timeout message has no em dashes and other network errors pass through unchanged', async (t) => {
  t.after(() => { globalThis.fetch = realFetch; });
  assert.doesNotMatch(timedOutMessage(15000), /—/);
  assert.equal(
    timedOutMessage(15000),
    "Noyce's background service took more than 15 seconds to answer. It may be busy importing chat history. Wait a moment and try again; if it keeps happening, restart Noyce.",
  );
  globalThis.fetch = async () => { throw new TypeError('Failed to fetch'); };
  await assert.rejects(new LocalSource().limits(), /Failed to fetch/);
});
