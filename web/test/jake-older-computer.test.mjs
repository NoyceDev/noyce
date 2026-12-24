import assert from 'node:assert/strict';
import { test } from 'node:test';
import { register } from 'node:module';

register('./ts-resolve-hook.mjs', import.meta.url);
const { askJake } = await import(new URL('../app-ui/data/jake.ts', import.meta.url));

test('a computer whose Noyce is from before Jake is named as the reason', async () => {
  const says = (message) => ({ command: async () => { throw new Error(message); } });
  await assert.rejects(askJake(says('Unsupported remote command'), 'state'), { message: 'The Noyce on this computer is from before Jake. Update it there, then try again.' });
  await assert.rejects(askJake(says('The computer did not answer.'), 'state'), { message: 'The computer did not answer.' });
});
