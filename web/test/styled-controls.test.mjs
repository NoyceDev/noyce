import assert from 'node:assert/strict';
import { readdirSync, readFileSync } from 'node:fs';
import { test } from 'node:test';

test('app controls use the shared dropdown and checkbox styles', () => {
  const root = new URL('../app-ui/', import.meta.url);
  const files = readdirSync(root, { recursive: true }).filter((file) => file.endsWith('.tsx'));
  const sources = files.map((file) => [file, readFileSync(new URL(file.replaceAll('\\', '/'), root), 'utf8')]);
  sources.push(['AppLockGate.tsx', readFileSync(new URL('../components/AppLockGate.tsx', import.meta.url), 'utf8')]);
  const violations = [];
  for (const [file, source] of sources) {
    // A colour picker is the system's own window: a list there only fills its swatches.
    if (/<select\b|<input\b(?=[^>]*\slist=)(?![^>]*type="color")/.test(source)) violations.push(`${file}: browser dropdown`);
    if (/<input\b(?=[^>]*type="checkbox")(?![^>]*className="control-check")/.test(source)) violations.push(`${file}: unstyled checkbox`);
  }
  assert.deepEqual(violations, []);
});
