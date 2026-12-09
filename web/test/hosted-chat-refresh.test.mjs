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

test('a chat listed under its native id still gets the folder its host runs in', async t => {
  const original = globalThis.fetch;
  t.after(() => { globalThis.fetch = original; });
  // Claude writes its own transcript, so the chat is listed under the native id while the
  // host record keeps the id Noyce started it with. The session row knows no folder.
  globalThis.fetch = async url => new Response(JSON.stringify(String(url).includes('/hosted')
    ? { sessions: [{ session_id: 'resume-99', agent: 'claude-code', repo_path: '\\\\wsl.localhost\\Ubuntu-22.04\\home\\a\\proj', started_at: '2026-12-07T09:00:00Z', native_id: 'claude-code:abc' }] }
    : { sessions: [{ id: 'claude-code:abc', agent: 'claude-code', surface: 'cli', managed: false, last_event_at: '2026-12-07T09:00:00Z' }] }), { status: 200 });
  const source = new LocalSource();
  const chats = await source.chats();
  assert.equal(chats.length, 1, 'the host record must not add a second row');
  assert.equal(chats[0].managed, true);
  assert.equal(chats[0].hostedId, 'resume-99');
  // Without this the composer reads limits for the Windows host instead of the distro.
  assert.equal(chats[0].workspace, '\\\\wsl.localhost\\Ubuntu-22.04\\home\\a\\proj');
});

test('a newly started hosted chat placeholder starts as running before the agent flushes its transcript', async t => {
  const original = globalThis.fetch;
  t.after(() => { globalThis.fetch = original; });
  globalThis.fetch = async url => new Response(JSON.stringify(String(url).includes('/hosted')
    ? { sessions: [{ session_id: 'new-1', agent: 'claude-code', repo_path: '/work/proj', started_at: '2026-12-09T10:00:00Z' }] }
    : { sessions: [] }), { status: 200 });
  const source = new LocalSource();
  const chats = await source.chats();
  assert.equal(chats.length, 1);
  assert.equal(chats[0].id, 'new-1');
  assert.equal(chats[0].state, 'running');
});
