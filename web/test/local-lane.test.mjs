// On the computer itself a window has six connections to Noyce, one of them for live news. Slow
// reads (Git, pull requests, worker plans) must leave room for the chat that was just opened.
import assert from 'node:assert/strict';
import test from 'node:test';
import { register } from 'node:module';

register('./ts-resolve-hook.mjs', import.meta.url);
const { LocalSource } = await import(new URL('../app-ui/data/local.ts', import.meta.url));

test('a chat is read at once while slow side reads are under way', async (t) => {
  const open = [];
  t.mock.method(globalThis, 'fetch', (path, init) => new Promise((resolve) => {
    const type = init?.body ? JSON.parse(init.body).type : String(path);
    open.push({ type, answer: (json) => resolve(new Response(JSON.stringify(json))) });
  }));
  const source = new LocalSource();
  // Everything a chat asks for when it is opened, too: it had to wait three seconds behind these.
  const slow = ['chat_mcp_servers', 'worktree_ports', 'worktree_status', 'running', 'git_pr_status', 'workers_list', 'orchestration_list', 'git_repo_state', 'git_stashes'];
  const reads = slow.map((type) => source.command({ type, session_id: 'a' }, type));
  await new Promise((done) => setImmediate(done));
  assert.ok(open.length <= 2, `${open.length} slow reads hold a connection`);

  const chat = source.messages('claude-code:b');
  const sent = source.command({ type: 'prompt', session_id: 'b', text: 'go on' }, 'prompt_ack');
  await new Promise((done) => setImmediate(done));
  const at = open.findIndex((it) => it.type.includes('/chat?'));
  assert.ok(at >= 0, 'the chat waits behind the slow reads');
  assert.ok(open.some((it) => it.type === 'prompt'), 'a message waits behind the slow reads');
  open[at].answer([]);
  assert.deepEqual(await chat, []);

  // Everything is still asked in the end.
  for (let i = 0; i < open.length; i++) {
    const { type, answer } = open[i];
    if (!type.startsWith('/')) answer({ type: type === 'prompt' ? 'prompt_ack' : type });
    await new Promise((done) => setImmediate(done));
  }
  await Promise.all([...reads, sent]);
});

test('machines that do not answer hold up nothing else', async (t) => {
  const asked = [];
  t.mock.method(globalThis, 'fetch', (path, init) => new Promise(() => { asked.push(init?.body ? JSON.parse(init.body).type : String(path)); }));
  const source = new LocalSource();
  for (const type of ['wsl_distros', 'ssh_targets', 'android_devices', 'session_changes', 'agent_graph']) source.command({ type }, type).catch(() => undefined);
  await new Promise((done) => setImmediate(done));
  assert.deepEqual(asked, ['wsl_distros', 'ssh_targets', 'android_devices', 'session_changes', 'agent_graph']);
});
