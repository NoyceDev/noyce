import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  MAX_ATTACHMENT_BYTES,
  attachmentPreviewKind,
  collectSessionSources,
  validateAttachmentFiles,
} from '../app-ui/shell/sources.ts';

test('validateAttachmentFiles rejects unsupported, empty, oversized, and duplicate files', () => {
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
    ['diagram.png', 'spec.pdf'],
  );
  assert.equal(result.errors.length, 5);
  assert.match(result.errors[0], /already attached/i);
  assert.match(result.errors[1], /not a supported file type/i);
  assert.match(result.errors[2], /empty/i);
  assert.match(result.errors[3], /15 MiB/i);
  assert.match(result.errors[4], /already attached/i);
});

test('attachmentPreviewKind classifies markdown, image, pdf, and text formats', () => {
  assert.deepEqual(attachmentPreviewKind('README.MD'), { kind: 'markdown', language: 'markdown' });
  assert.deepEqual(attachmentPreviewKind('photo.webp'), { kind: 'image', language: '' });
  assert.deepEqual(attachmentPreviewKind('report.pdf'), { kind: 'pdf', language: '' });
  assert.deepEqual(attachmentPreviewKind('data.json'), { kind: 'json', language: 'json' });
  assert.deepEqual(attachmentPreviewKind('run.log'), { kind: 'text', language: '' });
});

test('collectSessionSources extracts and deduplicates session attachment paths', () => {
  const sources = collectSessionSources([
    {
      role: 'user',
      text: 'Check these\n\nAttached files:\n- .gnomcode/attachments/a1-notes.md\n- .gnomcode/attachments/b2-spec.pdf',
    },
    { role: 'assistant', text: 'Reviewed.' },
    {
      role: 'user',
      text: 'Again\n\nAttached files:\n- .gnomcode/attachments/a1-notes.md\n- .gnomcode/attachments/c3-shot.png',
    },
  ]);

  assert.deepEqual(sources, [
    { path: '.gnomcode/attachments/a1-notes.md', name: 'a1-notes.md', kind: 'markdown' },
    { path: '.gnomcode/attachments/b2-spec.pdf', name: 'b2-spec.pdf', kind: 'pdf' },
    { path: '.gnomcode/attachments/c3-shot.png', name: 'c3-shot.png', kind: 'image' },
  ]);
});

test('collectSessionSources names attachments kept in the data folder by their file name', () => {
  const sources = collectSessionSources([
    {
      role: 'user',
      text: 'Look\n\nAttached files:\n- C:\\Users\\me\\.gnomcode\\attachments\\host-1\\a1-shot.png\n- /mnt/c/Users/me/.gnomcode/attachments/host-1/b2-notes.md',
    },
  ]);
  assert.deepEqual(sources.map((s) => s.name), ['a1-shot.png', 'b2-notes.md']);
});
