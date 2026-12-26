import test from 'node:test';
import assert from 'node:assert/strict';
import { countedComputers } from '../app-ui/data/source.ts';

const computer = (on, as_of = null) => ({ id: 'x', name: 'x', on, as_of });

test('the widgets name all computers only when each one counts', () => {
  assert.equal(countedComputers(undefined), null, 'an older desktop, or only one computer');
  assert.equal(countedComputers([computer(true)]), null);
  assert.equal(countedComputers([computer(true), computer(false, '2026-12-26T09:00:00Z')]), 'All computers');
  assert.equal(countedComputers([computer(true), computer(false)]), '1 of 2 computers');
});
