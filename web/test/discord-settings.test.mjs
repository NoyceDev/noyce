import assert from 'node:assert/strict';
import { test } from 'node:test';
import { discordAppIdProblem } from '../app-ui/ui/discord-helpers.ts';

test('discordAppIdProblem accepts snowflakes and explains everything else', () => {
  assert.equal(discordAppIdProblem(''), null);
  assert.equal(discordAppIdProblem(' 123456789012345678 '), null);
  assert.equal(discordAppIdProblem('12345678901234567'), null);
  assert.match(discordAppIdProblem('MTIz.abc.def'), /bot token/);
  assert.match(discordAppIdProblem('1234'), /17 to 20 digits/);
  assert.match(discordAppIdProblem('12345678901234567x'), /General Information/);
});
