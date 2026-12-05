import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  buildDiffItems,
  changeAtOffset,
  changeStarts,
  countChanges,
  extractFilePatch,
  ignoreWhitespace,
  stepChange,
  toSplitItems,
} from '../app-ui/ui/diff-nav.ts';
import { parseUnifiedPatch } from '../app-ui/ui/diff-review.ts';

/** A 40-line file where lines 10 and 30 changed, as git prints it with three lines of context. */
const SHORT = [
  '@@ -7,7 +7,7 @@ function a() {',
  ' l7', ' l8', ' l9', '-l10', '+L10', ' l11', ' l12', ' l13',
  '@@ -27,7 +27,8 @@ function b() {',
  ' l27', ' l28', ' l29', '-l30', '+L30', '+L30b', ' l31', ' l32', ' l33',
].join('\n');

/** The same change as a whole-file diff (git diff --unified=1000000). */
const FULL = [
  '@@ -1,40 +1,41 @@',
  ...Array.from({ length: 9 }, (_, i) => ` l${i + 1}`),
  '-l10', '+L10',
  ...Array.from({ length: 19 }, (_, i) => ` l${i + 11}`),
  '-l30', '+L30', '+L30b',
  ...Array.from({ length: 10 }, (_, i) => ` l${i + 31}`),
].join('\n');

const none = new Set();
const kinds = (items) => items.map((item) => (item.kind === 'line' ? item.row.type : item.kind === 'fold' ? `fold:${item.key}:${item.count}:${item.loaded ? 'here' : 'load'}` : item.kind));

test('the usual diff folds every gap between hunks, keyed by the first hidden line', () => {
  const items = buildDiffItems(parseUnifiedPatch(SHORT), { collapse: true, full: false, expanded: none });
  assert.deepEqual(kinds(items), [
    'fold:n1:6:load', 'ctx', 'ctx', 'ctx', 'del', 'add', 'ctx', 'ctx', 'ctx',
    'fold:n14:13:load', 'ctx', 'ctx', 'ctx', 'del', 'add', 'add', 'ctx', 'ctx', 'ctx',
    'fold:n35:null:load',
  ]);
  // The fold before a hunk keeps the hunk's function name.
  assert.equal(items[0].header, '@@ -7,7 +7,7 @@ function a() {');
  assert.equal(items[0].newStart, 1);
});

test('the whole file folds the same regions under the same keys, and an opened key stays open', () => {
  const rows = parseUnifiedPatch(FULL);
  const folded = buildDiffItems(rows, { collapse: true, full: true, expanded: none });
  const folds = folded.filter((item) => item.kind === 'fold');
  assert.deepEqual(folds.map((f) => [f.key, f.count, f.loaded]), [['n1', 6, true], ['n14', 13, true], ['n35', 7, true]]);
  assert.equal(folded.some((item) => item.kind === 'hunk'), false, 'a whole-file diff has no hunk header to show');

  const opened = buildDiffItems(rows, { collapse: true, full: true, expanded: new Set(['n14']) });
  assert.deepEqual(opened.filter((item) => item.kind === 'fold').map((f) => f.key), ['n1', 'n35']);
  assert.equal(opened.filter((item) => item.kind === 'line').length, rows.length - 1 - 6 - 7);

  const all = buildDiffItems(rows, { collapse: false, full: true, expanded: none });
  assert.equal(all.every((item) => item.kind === 'line'), true);
  assert.equal(all.length, rows.length - 1);
});

test('short unchanged runs are never folded, and new files have no gap after them', () => {
  const rows = parseUnifiedPatch(['@@ -1,8 +1,8 @@', ' a', '-b', '+B', ' c', ' d', ' e', ' f', '-g', '+G', ' h'].join('\n'));
  const items = buildDiffItems(rows, { collapse: true, full: true, expanded: none });
  assert.equal(items.some((item) => item.kind === 'fold'), false);
  // Fewer than three unchanged lines after the last change: the file ends there, so nothing is offered below.
  const atEnd = buildDiffItems(parseUnifiedPatch(['@@ -5,4 +5,4 @@', ' a', ' b', ' c', '-d', '+D'].join('\n')), { collapse: true, full: false, expanded: none });
  assert.deepEqual(kinds(atEnd), ['fold:n1:4:load', 'ctx', 'ctx', 'ctx', 'del', 'add']);
  const created = buildDiffItems(parseUnifiedPatch('@@ -0,0 +1,2 @@\n+one\n+two\n'), { collapse: true, full: false, expanded: none });
  assert.deepEqual(kinds(created), ['hunk', 'add', 'add']);
});

test('changes are counted and found the same way inline and side by side', () => {
  const rows = parseUnifiedPatch(SHORT);
  const inline = buildDiffItems(rows, { collapse: true, full: false, expanded: none });
  const split = toSplitItems(inline);
  assert.deepEqual(changeStarts(inline), [4, 13]);
  assert.equal(changeStarts(split).length, 2);
  assert.equal(countChanges(rows), 2);
  const second = split[changeStarts(split)[1]];
  assert.equal(second.left.text, 'l30');
  assert.equal(second.right.text, 'L30');
  assert.equal(split[changeStarts(split)[1] + 1].left, null, 'the extra added line pairs with nothing');
  assert.equal(split.filter((item) => item.kind === 'fold').length, 3, 'folds pass through to the side-by-side view');
});

test('Next and Previous change stop at the ends; the first press of Next goes to change 1', () => {
  assert.equal(stepChange(12, -1, 1), 0);
  assert.equal(stepChange(12, -1, -1), null);
  assert.equal(stepChange(12, 2, 1), 3);
  assert.equal(stepChange(12, 2, -1), 1);
  assert.equal(stepChange(12, 11, 1), null);
  assert.equal(stepChange(12, 0, -1), null);
  assert.equal(stepChange(0, -1, 1), null);
  // A current index left over from a longer view is clamped, not skipped past.
  assert.equal(stepChange(3, 7, -1), 1);
});

test('the change at a scroll position is found with a handful of reads, even in a large file', () => {
  const tops = Array.from({ length: 10_000 }, (_, i) => i * 100);
  let reads = 0;
  const topOf = (i) => { reads += 1; return tops[i]; };
  assert.equal(changeAtOffset(tops.length, topOf, 450_050), 4500);
  assert.ok(reads <= 15, `read ${reads} positions`);
  assert.equal(changeAtOffset(tops.length, (i) => tops[i], -1), -1);
  assert.equal(changeAtOffset(tops.length, (i) => tops[i], 10_000_000), 9999);
  assert.equal(changeAtOffset(0, () => 0, 5), -1);
});

test('Ignore whitespace turns re-indented lines into unchanged ones and drops hunks left without a change', () => {
  const patch = [
    '@@ -1,4 +1,4 @@',
    ' if (x) {',
    '-  run();',
    '-  stop();',
    '+    run();',
    '+    halt();',
    ' }',
    '@@ -20,3 +20,3 @@',
    ' a',
    '-b  =  1',
    '+b = 1',
    ' c',
  ].join('\n');
  const rows = parseUnifiedPatch(patch);
  const view = ignoreWhitespace(rows);
  assert.deepEqual(view.map((r) => [r.type, r.text]), [
    ['hunk', '@@ -1,4 +1,4 @@'],
    ['ctx', 'if (x) {'],
    ['ctx', '    run();'],
    ['del', '  stop();'],
    ['add', '    halt();'],
    ['ctx', '}'],
  ]);
  const runLine = view[2];
  assert.equal(runLine.oldLine, 2);
  assert.equal(runLine.newLine, 2);
  assert.equal(countChanges(view), 1);
  assert.equal(countChanges(ignoreWhitespace(parseUnifiedPatch('@@ -1,1 +1,1 @@\n-a  b\n+a b\n'))), 0);
});

test('Ignore whitespace stays fast on a very large rewritten block', () => {
  const dels = Array.from({ length: 3000 }, (_, i) => `-line ${i}`);
  const adds = Array.from({ length: 3000 }, (_, i) => `+  line ${i}`);
  const rows = parseUnifiedPatch(['@@ -1,3000 +1,3000 @@', ...dels, ...adds].join('\n'));
  const started = Date.now();
  const view = ignoreWhitespace(rows);
  assert.ok(Date.now() - started < 2000);
  assert.equal(countChanges(view), 0);
});

test('extractFilePatch picks one file out of a multi-file reply, renames included', () => {
  const diff = [
    'diff --git a/a.txt b/a.txt', '--- a/a.txt', '+++ b/a.txt', '@@ -1 +1 @@', '-a', '+A',
    'diff --git a/old.txt b/new.txt', 'similarity index 90%', 'rename from old.txt', 'rename to new.txt',
    '--- a/old.txt', '+++ b/new.txt', '@@ -1,2 +1,2 @@', ' x', '-y', '+Y', '',
  ].join('\n');
  assert.equal(extractFilePatch(diff, 'new.txt'), '@@ -1,2 +1,2 @@\n x\n-y\n+Y\n');
  assert.equal(extractFilePatch(diff, 'a.txt'), '@@ -1 +1 @@\n-a\n+A\n');
  assert.equal(extractFilePatch(diff, 'missing.txt'), '');
  assert.equal(extractFilePatch('diff --git a/x b/x\n', 'x'), '');
});
