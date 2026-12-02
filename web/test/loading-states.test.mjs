import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { resolve, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import { SLOW_LOADING_MS, slowLoadingMessage, loadErrorMessage } from '../app-ui/ui/loading.ts';

const root = resolve(dirname(fileURLToPath(import.meta.url)), '..');

test('slow loading threshold sits between 10 and 15 seconds', () => {
  assert.ok(SLOW_LOADING_MS >= 10_000 && SLOW_LOADING_MS <= 15_000, `expected 10-15s, got ${SLOW_LOADING_MS}`);
});

test('slowLoadingMessage gives a calm plain-English notice with optional reason', () => {
  assert.equal(
    slowLoadingMessage('insights'),
    'Still loading insights. It may be taking longer than usual.',
  );
  assert.equal(
    slowLoadingMessage('insights', 'All time can take a few seconds.'),
    'Still loading insights. All time can take a few seconds.',
  );
  assert.equal(
    slowLoadingMessage('this image', 'The file may be large'),
    'Still loading this image. The file may be large.',
  );
});

test('loadErrorMessage states what went wrong, why, and how to recover without double punctuation', () => {
  assert.equal(
    loadErrorMessage('insights', 'the desktop did not answer.'),
    'Could not load insights: the desktop did not answer. Check that Gnomcode is running, then retry.',
  );
  assert.equal(
    loadErrorMessage('limits', '', 'Try again in a moment.'),
    'Could not load limits: the desktop did not answer. Try again in a moment.',
  );
});

test('screens reuse Skeleton.tsx instead of raw Loading... strings or legacy .skeleton', () => {
  const files = [
    'app-ui/screens/Automations.tsx',
    'app-ui/screens/Compare.tsx',
    'app-ui/screens/Settings.tsx',
    'app-ui/shell/DeviceSection.tsx',
    'app-ui/shell/OrchestrationSection.tsx',
    'app-ui/shell/Search.tsx',
    'app-ui/shell/SessionToolbar.tsx',
    'app-ui/shell/TasksSection.tsx',
    'app-ui/ui/ImageViewer.tsx',
  ];
  for (const rel of files) {
    const src = readFileSync(resolve(root, rel), 'utf8');
    assert.doesNotMatch(src, />Loading(?:\s+[a-z]+)?\.\.\.</, `${rel} should use Skeleton.tsx instead of raw Loading... text`);
    assert.doesNotMatch(src, /className="skeleton"/, `${rel} should use SkImage/Skeleton.tsx instead of legacy .skeleton`);
  }
});
