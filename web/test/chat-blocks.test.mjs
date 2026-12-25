// The transcript's groups of tool steps keep who they are while the chat grows at either end.
import assert from 'node:assert/strict';
import test from 'node:test';
import { register } from 'node:module';

register('./ts-resolve-hook.mjs', import.meta.url);
const { blocks } = await import(new URL('../app-ui/screens/chat-blocks.ts', import.meta.url));

const at = '2026-12-25T10:00:00Z';
const said = (id, role = 'assistant') => ({ id, role, text: `text of ${id}`, tool: null, at });
const step = (id, tool = 'Bash') => ({ id, role: 'tool', text: tool === 'image' ? '[Image][Image]' : `ran ${id}`, tool, at });
const groups = (list) => list.filter((b) => b.kind === 'tools').map((b) => b.key);

test('older messages above leave every group its key', () => {
  const keys = new Map();
  const page = [said('u2', 'user'), step('s3'), said('a2'), step('s4'), said('a3')];
  const before = groups(blocks(page, keys));
  const after = groups(blocks([said('u1', 'user'), step('s1'), said('a1'), ...page], keys));
  assert.equal(before.length, 2);
  assert.deepEqual(after.slice(1), before);
  assert.equal(new Set(after).size, 3);
});

test('a group cut by the page keeps its key when its earlier steps arrive, and while new ones do', () => {
  const keys = new Map();
  const [cut] = groups(blocks([step('s2'), step('s3'), said('a1')], keys));
  assert.deepEqual(groups(blocks([said('u1', 'user'), step('s1'), step('s2'), step('s3'), said('a1')], keys)), [cut]);
  const [last] = groups(blocks([said('u1', 'user'), step('s9')], keys));
  assert.deepEqual(groups(blocks([said('u1', 'user'), step('s9'), step('i1', 'image')], keys)), [last]);
});

test('two groups never share a key, also when one is split', () => {
  const keys = new Map();
  blocks([step('s1'), step('s2')], keys);
  const split = groups(blocks([step('s1'), said('a1'), step('s2')], keys));
  assert.equal(new Set(split).size, 2);
});

test('steps, screenshots, thoughts and empty messages are told apart', () => {
  const list = blocks([{ ...said('x'), text: ' ' }, { ...said('sys'), role: 'system' }, step('s1'), step('i1', 'image'), { ...said('t1'), thought: true }, said('a1')]);
  assert.deepEqual(list.map((b) => b.kind), ['tools', 'thought', 'message']);
  assert.deepEqual(list[0].images, [{ id: 'i1', count: 2 }]);
  assert.equal(list[0].steps.length, 1);
});
