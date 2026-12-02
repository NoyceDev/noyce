import assert from 'node:assert/strict';
import { test } from 'node:test';
import { bytes } from '../app-ui/ui/format.ts';

test('bytes reads like a file manager', () => {
  assert.equal(bytes(1), '1 byte');
  assert.equal(bytes(820), '820 bytes');
  assert.equal(bytes(2048), '2.0 KB');
  assert.equal(bytes(1_450_000), '1.4 MB');
  assert.equal(bytes(250_000_000), '250 MB');
  assert.equal(bytes(2_100_000_000), '2.1 GB');
  assert.equal(bytes(Number.NaN), 'unknown size');
});
