import assert from 'node:assert/strict';
import test from 'node:test';
import { register } from 'node:module';
register('./ts-resolve-hook.mjs', import.meta.url);

const { terminalNote, agentTerminalAvailable } = await import('../app-ui/screens/terminal-note.ts');

test('a chat Noyce started is never called an external session', () => {
  assert.ok(agentTerminalAvailable({ managed: true }));
  assert.ok(agentTerminalAvailable({ hostedId: 'h' }));
  assert.match(terminalNote({ managed: true }, false), /^Agent terminal/);
});

test('ownership not known yet (a snapshot row) does not claim an external session', () => {
  assert.ok(agentTerminalAvailable({}));
  assert.doesNotMatch(terminalNote({}, false), /External session/);
});

test('only a chat known to run outside Noyce is external', () => {
  assert.ok(!agentTerminalAvailable({ managed: false }));
  assert.match(terminalNote({ managed: false }, false), /^External session/);
  assert.match(terminalNote({ managed: false, canContinueHere: false }, false), /belongs to the app/);
});
