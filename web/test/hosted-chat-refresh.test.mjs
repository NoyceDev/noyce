import assert from 'node:assert/strict';
import test from 'node:test';
import { register } from 'node:module';
register('./ts-resolve-hook.mjs', import.meta.url);
const { LocalSource } = await import('../app-ui/data/local.ts');
test('a matching hosted Codex chat stays managed after each list refresh', async t => {
  const original = globalThis.fetch;
  t.after(() => { globalThis.fetch = original; });
  globalThis.fetch = async url => new Response(JSON.stringify(String(url).includes('/hosted')
    ? { sessions: [{ session_id: 'chat-1', agent: 'codex', repo_path: '/work', started_at: '2026-12-07T09:00:00Z' }] }
    : { sessions: [{ id: 'chat-1', agent: 'codex', surface: 'ide', managed: false, project_name: 'work', last_event_at: '2026-12-07T09:00:00Z' }] }), { status: 200 });
  const source = new LocalSource();
  for (let i = 0; i < 2; i++) {
    const chats = await source.chats();
    assert.equal(chats.length, 1);
    assert.equal(chats[0].managed, true);
    assert.equal(chats[0].hostedId, 'chat-1');
  }
});
