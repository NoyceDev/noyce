import assert from 'node:assert/strict';
import test from 'node:test';
import { register } from 'node:module';

register('./ts-resolve-hook.mjs', import.meta.url);
const { LocalSource } = await import(new URL('../app-ui/data/local.ts', import.meta.url));
const { DemoSource } = await import(new URL('../app-ui/data/demo.ts', import.meta.url));

test('LocalSource.deleteChat keeps Noyce-only delete by default and only passes delete_everywhere=1 when selected', async () => {
  const calls = [];
  const originalFetch = globalThis.fetch;
  globalThis.fetch = async (url, init) => {
    calls.push({ url, method: init?.method });
    return new Response(JSON.stringify({ ok: true }), { status: 200, headers: { 'Content-Type': 'application/json' } });
  };
  try {
    const source = new LocalSource();
    await source.deleteChat('sess/1');
    await source.deleteChat('sess/1', { deleteEverywhere: false });
    await source.deleteChat('sess/1', { deleteEverywhere: true });
    assert.deepEqual(calls, [
      { url: '/api/v1/sessions/sess%2F1', method: 'DELETE' },
      { url: '/api/v1/sessions/sess%2F1', method: 'DELETE' },
      { url: '/api/v1/sessions/sess%2F1?delete_everywhere=1', method: 'DELETE' },
    ]);
  } finally {
    globalThis.fetch = originalFetch;
  }
});

test('DemoSource.deleteChat forwards delete_everywhere only when selected', async () => {
  const sent = [];
  const source = new DemoSource();
  source.command = async (request) => {
    sent.push(request);
    return { type: 'chat_presentation_ack' };
  };
  await source.deleteChat('c1');
  await source.deleteChat('c1', { deleteEverywhere: false });
  await source.deleteChat('c1', { deleteEverywhere: true });
  assert.deepEqual(sent, [
    { type: 'chat_presentation', session_id: 'c1', action: 'delete' },
    { type: 'chat_presentation', session_id: 'c1', action: 'delete' },
    { type: 'chat_presentation', session_id: 'c1', action: 'delete', delete_everywhere: true },
  ]);
});
