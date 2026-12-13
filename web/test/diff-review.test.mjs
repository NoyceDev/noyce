import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  anchorComments,
  anchorContext,
  buildSideBySideRows,
  formatReviewFeedback,
  markSent,
  parseUnifiedPatch,
  reanchorComment,
  reviewBatch,
  reviewSummary,
  reviewTargets,
  setResolved,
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

/** A comment saved the way DiffView saves one: anchored by its text and the lines around it. */
function commentOn(rows, side, line, endLine, extra = {}) {
  const row = rows.find((r) => r.type !== 'hunk' && (side === 'old' ? r.oldLine : r.newLine) === line);
  return {
    id: extra.id ?? `c${line}`,
    file: 'src/greet.ts',
    side,
    line,
    ...(endLine ? { endLine } : {}),
    baseRevision: 'rev-1',
    hunkFingerprint: row.hunkFingerprint,
    body: extra.body ?? 'Rename b',
    createdAt: '2026-12-01T00:00:00Z',
    ...anchorContext(rows, side, line, endLine),
    ...extra,
  };
}

test('anchorContext keeps the commented text and up to three neighbouring lines on the same side', () => {
  const rows = parseUnifiedPatch([
    '@@ -1,7 +1,7 @@', ' one', ' two', ' three', ' four', '-five', '+FIVE', ' six', ' seven',
  ].join('\n'));
  assert.deepEqual(anchorContext(rows, 'new', 5), { quote: 'FIVE', before: ['two', 'three', 'four'], after: ['six', 'seven'] });
  assert.deepEqual(anchorContext(rows, 'old', 5), { quote: 'five', before: ['two', 'three', 'four'], after: ['six', 'seven'] });
  assert.deepEqual(anchorContext(rows, 'new', 1, 2), { quote: 'one\ntwo', before: [], after: ['three', 'four', 'FIVE'] });
});

test('a comment stays put while its text is unchanged, follows it when lines above are added, and goes outdated when it is gone', () => {
  const rows = parseUnifiedPatch(SAMPLE_PATCH);
  const comment = commentOn(rows, 'new', 11);
  assert.deepEqual(reanchorComment(comment, rows), { status: 'current', line: 11, endLine: undefined });

  // The agent adds two lines above: the same text and neighbours now sit two lines lower.
  const shifted = parseUnifiedPatch([
    '@@ -10,4 +10,6 @@ function greet() {',
    '+// added one',
    '+// added two',
    ' const a = 1;',
    '-const b = 2;',
    '+const b = 3;',
    ' return a + b;',
  ].join('\n'));
  assert.deepEqual(reanchorComment(comment, shifted), { status: 'moved', line: 13, endLine: undefined });

  // The agent rewrites the line: the comment is outdated and keeps its original line and quote.
  const rewritten = parseUnifiedPatch(SAMPLE_PATCH.replace('+const b = 3;', '+const b = 99;'));
  assert.deepEqual(reanchorComment(comment, rewritten), { status: 'outdated', line: 11, endLine: undefined });
  const feedback = formatReviewFeedback([comment], new Map([[comment.id, reanchorComment(comment, rewritten)]]));
  assert.match(feedback, /src\/greet\.ts.*new:11.*\[outdated/);
  assert.match(feedback, /> const b = 3;/);
  // An unknown file (its diff not loaded) keeps the saved line.
  assert.equal(reanchorComment(comment, []).status, 'unknown');
});

test('with the same text in two places, the copy whose neighbours match wins over the nearer line number', () => {
  const before = parseUnifiedPatch([
    '@@ -1,5 +1,5 @@', ' function a() {', '-  return 1;', '+  return 2;', ' }', ' ', ' function b() {',
  ].join('\n'));
  const comment = commentOn(before, 'new', 2);
  // The agent moves function a below function b; b gets an identical return line first.
  const after = parseUnifiedPatch([
    '@@ -1,6 +1,9 @@', ' function b() {', '+  return 2;', '+}', '+', ' function a() {', '-  return 1;', '+  return 2;', ' }', ' ',
  ].join('\n'));
  assert.deepEqual(reanchorComment(comment, after), { status: 'moved', line: 6, endLine: undefined });
});

test('a short repeated line is outdated when none of its neighbours survive', () => {
  const rows = parseUnifiedPatch(['@@ -1,3 +1,3 @@', ' if (ok) {', '-  go();', '+  run();', ' }'].join('\n'));
  const comment = commentOn(rows, 'new', 3);
  assert.equal(comment.quote, '}');
  const elsewhere = parseUnifiedPatch(['@@ -10,3 +10,3 @@', ' while (x) {', '-  a();', '+  b();', ' }'].join('\n'));
  assert.equal(reanchorComment(comment, elsewhere).status, 'outdated');
});

test('a multi-line comment moves as a block and keeps its range length', () => {
  const rows = parseUnifiedPatch(['@@ -1,3 +1,4 @@', ' start', '+first new', '+second new', ' end'].join('\n'));
  const comment = commentOn(rows, 'new', 2, 3);
  assert.equal(comment.quote, 'first new\nsecond new');
  const shifted = parseUnifiedPatch(['@@ -1,3 +1,5 @@', '+header', ' start', '+first new', '+second new', ' end'].join('\n'));
  assert.deepEqual(reanchorComment(comment, shifted), { status: 'moved', line: 3, endLine: 4 });
});

test('comments saved before quotes existed are checked by hunk and line', () => {
  const rows = parseUnifiedPatch(SAMPLE_PATCH);
  const legacy = { ...commentOn(rows, 'new', 11) };
  delete legacy.quote;
  delete legacy.before;
  delete legacy.after;
  assert.equal(reanchorComment(legacy, rows).status, 'current');
  assert.equal(reanchorComment(legacy, parseUnifiedPatch(SAMPLE_PATCH.replace('+const b = 3;', '+const b = 4;'))).status, 'outdated');
});

test('resolved comments stay listed but leave the batch; reopened ones come back; sent ones are marked', () => {
  const rows = parseUnifiedPatch(SAMPLE_PATCH);
  const a = commentOn(rows, 'new', 11, undefined, { id: 'a', body: 'First' });
  const b = commentOn(rows, 'new', 10, undefined, { id: 'b', body: 'Second' });
  let comments = [a, b];
  assert.deepEqual(reviewBatch(comments).map((c) => c.id), ['a', 'b']);

  comments = setResolved(comments, 'a', true);
  assert.equal(comments[0].resolved, true);
  assert.deepEqual(reviewBatch(comments).map((c) => c.id), ['b']);
  const anchors = anchorComments(comments, new Map([['src/greet.ts', rows]]));
  assert.deepEqual(reviewSummary(comments, anchors), { open: 1, resolved: 1, outdated: 0 });
  const text = formatReviewFeedback(reviewBatch(comments), anchors);
  assert.doesNotMatch(text, /First/);
  assert.match(text, /Second/);

  comments = markSent(comments, new Set(['b']), '2026-12-04T10:00:00Z');
  assert.equal(comments[1].sentAt, '2026-12-04T10:00:00Z');
  assert.equal(comments[0].sentAt, undefined);
  assert.match(formatReviewFeedback(reviewBatch(comments), anchors), /\[sent before, still open\]/);

  comments = setResolved(comments, 'a', false);
  assert.equal('resolved' in comments[0], false, 'reopening removes the flag rather than storing false');
  assert.deepEqual(reviewBatch(comments).map((c) => c.id), ['a', 'b']);
  // Comments on files whose diff is not loaded are not guessed at.
  const other = { ...a, id: 'x', file: 'src/other.ts' };
  assert.equal(anchorComments([other], new Map()).get('x').status, 'unknown');
});

test('a batch sent to another chat says whose changes it is about', () => {
  const rows = parseUnifiedPatch(SAMPLE_PATCH);
  const c = commentOn(rows, 'new', 11);
  const text = formatReviewFeedback([c], anchorComments([c], new Map([['src/greet.ts', rows]])), { fromChat: 'Build the checkout flow' });
  assert.match(text, /^Diff review comments:\nThese comments are about the changes in the chat "Build the checkout flow"\./);
  assert.equal(formatReviewFeedback([], new Map()), '');
});

test('review targets: the owner first, then managed, unarchived chats of the same project, newest first', () => {
  const owner = { id: 'me', title: 'Build checkout', agent: 'claude-code', project: 'store' };
  const chats = [
    owner,
    { id: 'old', title: 'Old', agent: 'codex', project: 'store', lastAt: '2026-11-01T00:00:00Z' },
    { id: 'new', title: 'New', agent: 'codex', project: 'store', lastAt: '2026-12-03T00:00:00Z' },
    { id: 'watched', title: 'Watched', agent: 'codex', project: 'store', managed: false },
    { id: 'archived', title: 'Archived', agent: 'codex', project: 'store', archived: true },
    { id: 'elsewhere', title: 'Elsewhere', agent: 'codex', project: 'infra' },
    { id: 'new', title: 'New (duplicate)', agent: 'codex', project: 'store' },
  ];
  assert.deepEqual(reviewTargets(chats, owner).map((t) => [t.id, t.owner]), [['me', true], ['new', false], ['old', false]]);
  assert.deepEqual(reviewTargets(null, owner).map((t) => t.id), ['me']);
  assert.equal(reviewTargets(chats, owner, 1).length, 2);
});

test('review targets: a chat Noyce only watches sends its review to the other chats, or to none', () => {
  const owner = { id: 'me', title: 'Runs in Claude desktop', agent: 'claude-code', project: 'store', managed: false };
  const chats = [
    owner,
    { id: 'codex', title: 'Fix cart', agent: 'codex', project: 'store', lastAt: '2026-12-03T00:00:00Z' },
    { id: 'cli', title: 'Aider run', agent: 'generic-cli', project: 'store', lastAt: '2026-12-02T00:00:00Z' },
    { id: 'watched', title: 'Also watched', agent: 'claude-code', project: 'store', managed: false },
  ];
  // The watched chat itself is not a target, and neither is another watched chat.
  assert.deepEqual(reviewTargets(chats, owner).map((t) => [t.id, t.owner]), [['codex', false], ['cli', false]]);
  // With no other Noyce chat in the project the list is empty: the review then starts a new chat.
  assert.deepEqual(reviewTargets([owner, chats[3]], owner), []);
  // The message to another chat names the chat the changes came from.
  const rows = parseUnifiedPatch('@@ -1,2 +1,2 @@\n-const a = 1;\n+const a = 2;\n const b = 3;\n');
  const c = commentOn(rows, 'new', 1);
  const text = formatReviewFeedback([c], anchorComments([c], new Map([['src/greet.ts', rows]])), { fromChat: owner.title });
  assert.match(text, /These comments are about the changes in the chat "Runs in Claude desktop"\./);
});

test('patch parsing follows the hunk header counts: no phantom blank line, and content that looks like a header stays', () => {
  // A diff joined with an extra newline must not grow a blank fourth line.
  const rows = parseUnifiedPatch('@@ -1,3 +1,3 @@\n const x = 1;\n-const y = 2;\n+const y = 3;\n export { x, y };\n\n');
  assert.deepEqual(rows.filter((r) => r.type !== 'hunk').map((r) => [r.type, r.oldLine, r.newLine, r.text]), [
    ['ctx', 1, 1, 'const x = 1;'], ['del', 2, null, 'const y = 2;'], ['add', null, 2, 'const y = 3;'], ['ctx', 3, 3, 'export { x, y };'],
  ]);
  // A removed SQL comment ("-- note") reads "--- note" in the diff; it is a line of the hunk, not a file header.
  const sql = parseUnifiedPatch('diff --git a/q.sql b/q.sql\n--- a/q.sql\n+++ b/q.sql\n@@ -1,2 +1,1 @@\n--- note\n SELECT 1;\n\\ No newline at end of file\n');
  assert.deepEqual(sql.filter((r) => r.type !== 'hunk').map((r) => [r.type, r.text]), [['del', '-- note'], ['ctx', 'SELECT 1;']]);
});

test('DiffView new-chat review offer includes model selection and Chat wires source.launch with model', async () => {
  const { readFileSync } = await import('node:fs');
  const diffView = readFileSync(new URL('../app-ui/ui/DiffView.tsx', import.meta.url), 'utf8');
  const chat = readFileSync(new URL('../app-ui/screens/Chat.tsx', import.meta.url), 'utf8');
  assert.match(diffView, /models\?:\s*Model\[\]/);
  assert.match(diffView, /aria-label="Model"/);
  assert.match(diffView, /newChat\.start\(agentId,\s*feedbackText,\s*id,\s*pickedNewModel \|\| undefined\)/);
  assert.match(chat, /source\.launch\(agent,\s*reviewFolder,\s*model\)/);
});
