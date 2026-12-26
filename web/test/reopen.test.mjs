import test from 'node:test';
import assert from 'node:assert/strict';
import { register } from 'node:module';
register('./ts-resolve-hook.mjs', import.meta.url);

const { reopenLine, stillOpening } = await import('../app-ui/ui/reopen.ts');
const chat = (session_id, over = {}) => ({ session_id, agent: 'codex', ...over });

test('the line counts the chats, then how far they are, then what did not come back', () => {
  const nine = Array.from({ length: 9 }, (_, i) => chat(`c${i}`));
  assert.equal(reopenLine(nine, []), '9 chats were running when Noyce closed.');
  assert.equal(reopenLine([chat('a')], []), '1 chat was running when Noyce closed.');
  assert.equal(reopenLine([chat('b'), chat('c')], ['a', 'b', 'c']), 'Reopening 3 chats: 1 done.');
  assert.equal(stillOpening([chat('b')], ['a', 'b']), true);
  const stuck = [chat('b', { reason: 'Its folder is gone.' })];
  assert.equal(stillOpening(stuck, ['a', 'b']), false);
  assert.equal(reopenLine(stuck, ['a', 'b']), '1 chat could not be reopened.');
  assert.equal(reopenLine([...stuck, chat('z')], ['a', 'b']), '2 chats were running when Noyce closed.');
});
