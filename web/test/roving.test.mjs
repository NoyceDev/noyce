import assert from 'node:assert/strict';
import test from 'node:test';
import { rovingIndex } from '../app-ui/ui/roving.ts';

test('arrow keys move within a tab list or radio group and wrap; Home and End jump', () => {
  assert.equal(rovingIndex('ArrowRight', 0, 3), 1);
  assert.equal(rovingIndex('ArrowRight', 2, 3), 0);
  assert.equal(rovingIndex('ArrowLeft', 0, 3), 2);
  assert.equal(rovingIndex('ArrowDown', 1, 3), 2);
  assert.equal(rovingIndex('Home', 2, 3), 0);
  assert.equal(rovingIndex('End', 0, 3), 2);
  assert.equal(rovingIndex('Enter', 0, 3), null);
  assert.equal(rovingIndex('ArrowRight', 0, 0), null);
});
