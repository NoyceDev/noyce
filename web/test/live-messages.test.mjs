import assert from 'node:assert/strict';
import test from 'node:test';
import { register } from 'node:module';

register('./ts-resolve-hook.mjs', import.meta.url);
const { hasMessagesFor } = await import(new URL('../app-ui/data/message-news.ts', import.meta.url));

test('an open chat reloads only for news about itself, under any id it goes by', () => {
  const news = { topics: ['messages'], deleted: [], chats: ['claude-code:abc', 'host-1'] };
  assert.equal(hasMessagesFor(news, 'claude-code:abc'), true);
  assert.equal(hasMessagesFor(news, 'other', 'host-1'), true, 'a hosted chat matches by its host id');
  assert.equal(hasMessagesFor(news, 'codex:zzz', undefined), false);
});

test('a reconnect or a burst too large to name reloads every open chat', () => {
  assert.equal(hasMessagesFor({ topics: ['*'] }, 'any'), true);
  assert.equal(hasMessagesFor({ topics: ['messages'], chats: ['*'] }, 'any'), true);
});

test('other changes are not message news', () => {
  assert.equal(hasMessagesFor({ topics: ['chats'], deleted: ['claude-code:abc'] }, 'claude-code:abc'), false);
  assert.equal(hasMessagesFor({ topics: ['messages'] }, 'claude-code:abc'), false, 'no chats named');
});
