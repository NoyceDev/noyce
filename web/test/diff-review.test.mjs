import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  buildSideBySideRows,
  formatReviewFeedback,
  isCommentStale,
  parseUnifiedPatch,
} from '../app-ui/ui/diff-review.ts';

const SAMPLE_PATCH = [
  '@@ -10,4 +10,4 @@ function greet() {',
  ' const a = 1;',
  '-const b = 2;',
  '+const b = 3;',
  ' return a + b;',
].join('\n');

test('parseUnifiedPatch tracks old/new line numbers and deterministic hunk fingerprints', () => {
  const rows = parseUnifiedPatch(SAMPLE_PATCH);
  assert.equal(rows[0].type, 'hunk');
  assert.deepEqual(
    rows.slice(1).map((r) => [r.type, r.oldLine, r.newLine]),
    [
      ['ctx', 10, 10],
      ['del', 11, null],
      ['add', null, 11],
      ['ctx', 12, 12],
    ],
  );
  assert.ok(rows[1].hunkFingerprint.length > 0);
  assert.equal(rows[1].hunkFingerprint, rows[2].hunkFingerprint);
});

test('buildSideBySideRows pairs consecutive deletions and additions', () => {
  const rows = parseUnifiedPatch(SAMPLE_PATCH);
  const sbs = buildSideBySideRows(rows);
  assert.equal(sbs.length, 4);
  assert.equal(sbs[0].hunk?.type, 'hunk');
  assert.equal(sbs[1].left?.line, 10);
  assert.equal(sbs[1].right?.line, 10);
  assert.equal(sbs[2].left?.kind, 'del');
  assert.equal(sbs[2].right?.kind, 'add');
});

test('isCommentStale detects edited hunk fingerprints and changed base revisions', () => {
  const rows = parseUnifiedPatch(SAMPLE_PATCH);
  const addRow = rows.find((r) => r.type === 'add');
  const comment = {
    id: 'c1',
    file: 'src/greet.ts',
    side: 'new',
    line: addRow.newLine,
    baseRevision: 'rev-1',
    hunkFingerprint: addRow.hunkFingerprint,
    body: 'Rename b',
    createdAt: '2026-12-01T00:00:00Z',
  };

  assert.equal(isCommentStale(comment, rows, 'rev-1'), false);
  assert.equal(isCommentStale(comment, rows, 'rev-2'), true);

  const editedRows = parseUnifiedPatch(SAMPLE_PATCH.replace('+const b = 3;', '+const b = 99;'));
  assert.equal(isCommentStale(comment, editedRows, 'rev-1'), true);

  const formatted = formatReviewFeedback([comment], new Set(['c1']));
  assert.match(formatted, /src\/greet\.ts.*new:11.*\[stale\]/);
  assert.match(formatted, /Rename b/);
});
