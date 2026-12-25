import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  MAX_ATTACHMENT_BYTES,
  attachmentPreviewKind,
  collectSessionSources,
  splitAttachmentsText,
  validateAttachmentFiles,
} from '../app-ui/shell/sources.ts';

test('validateAttachmentFiles takes any kind of file but no empty, oversized, and duplicate files', () => {
  const existing = [{ name: 'notes.md', size: 120 }];
  const incoming = [
    { name: 'notes.md', size: 120 },
    { name: 'script.exe', size: 64 },
    { name: 'empty.txt', size: 0 },
    { name: 'huge.pdf', size: MAX_ATTACHMENT_BYTES + 1 },
    { name: 'diagram.png', size: 2048 },
    { name: 'diagram.png', size: 2048 },
    { name: 'spec.pdf', size: 1024 },
  ];

  const result = validateAttachmentFiles(existing, incoming);
  assert.deepEqual(
    result.accepted.map((file) => file.name),
    ['script.exe', 'diagram.png', 'spec.pdf'],
  );
  assert.equal(result.errors.length, 4);
  assert.match(result.errors[0], /already attached/i);
  assert.match(result.errors[1], /empty/i);
  assert.match(result.errors[2], /15 MiB/i);
  assert.match(result.errors[3], /already attached/i);
});

test('attachmentPreviewKind classifies markdown, image, pdf, and text formats', () => {
  assert.deepEqual(attachmentPreviewKind('README.MD'), { kind: 'markdown', language: 'markdown' });
  assert.deepEqual(attachmentPreviewKind('photo.webp'), { kind: 'image', language: '' });
  assert.deepEqual(attachmentPreviewKind('report.pdf'), { kind: 'pdf', language: '' });
  for (const name of ['brief.docx', 'talk.PPTX', 'budget.xlsx']) assert.deepEqual(attachmentPreviewKind(name), { kind: 'document', language: '' });
  assert.deepEqual(attachmentPreviewKind('data.json'), { kind: 'json', language: 'json' });
  assert.deepEqual(attachmentPreviewKind('setup.exe'), { kind: 'binary', language: '' });
  assert.deepEqual(attachmentPreviewKind('run.log'), { kind: 'text', language: '' });
});

test('the words Noyce saves beside a document for the agent are not shown as a file', () => {
  const raw = 'Read this\n\nAttached files:\n- /a/brief.docx\n- /a/brief.docx.noyce.md\n- /a/notes.md';
  assert.deepEqual(splitAttachmentsText(raw), { body: 'Read this', files: ['/a/brief.docx', '/a/notes.md'] });
});

test('collectSessionSources extracts and deduplicates session attachment paths', () => {
  const sources = collectSessionSources([
    {
      role: 'user',
      text: 'Check these\n\nAttached files:\n- .noyce/attachments/a1-notes.md\n- .noyce/attachments/b2-spec.pdf',
    },
    { role: 'assistant', text: 'Reviewed.' },
    {
      role: 'user',
      text: 'Again\n\nAttached files:\n- .noyce/attachments/a1-notes.md\n- .noyce/attachments/c3-shot.png',
    },
  ]);

  assert.deepEqual(sources, [
    { path: '.noyce/attachments/a1-notes.md', name: 'a1-notes.md', kind: 'markdown' },
    { path: '.noyce/attachments/b2-spec.pdf', name: 'b2-spec.pdf', kind: 'pdf' },
    { path: '.noyce/attachments/c3-shot.png', name: 'c3-shot.png', kind: 'image' },
  ]);
});

test('collectSessionSources names attachments kept in the data folder by their file name', () => {
  const sources = collectSessionSources([
    {
      role: 'user',
      text: 'Look\n\nAttached files:\n- C:\\Users\\me\\.noyce\\attachments\\host-1\\a1-shot.png\n- /mnt/c/Users/me/.noyce/attachments/host-1/b2-notes.md',
    },
  ]);
  assert.deepEqual(sources.map((s) => s.name), ['a1-shot.png', 'b2-notes.md']);
});

test('splitAttachmentsText consumes only contiguous bullet lines and preserves trailing text', () => {
  const afterBlank = splitAttachmentsText(
    'First message\n\nAttached files:\n- .noyce/attachments/a1-notes.md\n\nSecond queued message',
  );
  assert.deepEqual(afterBlank, {
    body: 'First message\n\nSecond queued message',
    files: ['.noyce/attachments/a1-notes.md'],
  });

  const afterNonBullet = splitAttachmentsText(
    'First message\n\nAttached files:\n- .noyce/attachments/a1-notes.md\nNot a bullet line',
  );
  assert.deepEqual(afterNonBullet, {
    body: 'First message\n\nNot a bullet line',
    files: ['.noyce/attachments/a1-notes.md'],
  });
});

test('splitAttachmentsText and collectSessionSources handle multiple Attached files blocks and queued messages', () => {
  const merged = [
    'First queued prompt',
    '',
    'Attached files:',
    '- .noyce/attachments/a1-notes.md',
    '- .noyce/attachments/b2-spec.pdf',
    '',
    'Second queued prompt',
    '',
    'Attached files:',
    '- .noyce/attachments/c3-shot.png',
    '- .noyce/attachments/a1-notes.md',
  ].join('\n');

  assert.deepEqual(splitAttachmentsText(merged), {
    body: 'First queued prompt\n\nSecond queued prompt',
    files: [
      '.noyce/attachments/a1-notes.md',
      '.noyce/attachments/b2-spec.pdf',
      '.noyce/attachments/c3-shot.png',
      '.noyce/attachments/a1-notes.md',
    ],
  });

  const sources = collectSessionSources([{ role: 'user', text: merged }]);
  assert.deepEqual(sources, [
    { path: '.noyce/attachments/a1-notes.md', name: 'a1-notes.md', kind: 'markdown' },
    { path: '.noyce/attachments/b2-spec.pdf', name: 'b2-spec.pdf', kind: 'pdf' },
    { path: '.noyce/attachments/c3-shot.png', name: 'c3-shot.png', kind: 'image' },
  ]);
});
