import assert from 'node:assert/strict';
import test from 'node:test';
import { trapTarget } from '../app-ui/ui/focus-trap.ts';

test('Tab wraps inside a modal and never leaves it', () => {
  assert.equal(trapTarget(2, 3, false), 0, 'Tab on the last control goes to the first');
  assert.equal(trapTarget(0, 3, true), 2, 'Shift+Tab on the first goes to the last');
  assert.equal(trapTarget(1, 3, false), null, 'in the middle the browser moves normally');
  assert.equal(trapTarget(-1, 3, false), 0, 'focus outside comes back to the first control');
  assert.equal(trapTarget(-1, 3, true), 2);
  assert.equal(trapTarget(-1, 0, false), null);
});
