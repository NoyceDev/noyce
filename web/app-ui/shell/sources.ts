export const MAX_ATTACHMENT_BYTES = 15 * 1024 * 1024;

export const ALLOWED_ATTACHMENT_EXTENSIONS = new Set([
  'png', 'jpg', 'jpeg', 'webp', 'gif', 'txt', 'md', 'log', 'json', 'csv', 'pdf', 'docx', 'pptx', 'xlsx',
  'mp4', 'mov', 'webm', 'mkv', 'avi', 'mp3', 'wav', 'm4a', 'ogg', 'flac', 'srt', 'vtt',
]);

/** For a file input's `accept`. */
export const ATTACHMENT_ACCEPT = [...ALLOWED_ATTACHMENT_EXTENSIONS].map((it) => `.${it}`).join(',');

export interface AttachmentLike {
  name: string;
  size: number;
}

export interface SessionSourceItem {
  path: string;
  name: string;
  kind: string;
}

function fileExtension(filename: string): string {
  const base = filename.replace(/\\/g, '/').split('/').pop() || '';
  const dot = base.lastIndexOf('.');
  return dot > 0 ? base.slice(dot + 1).toLowerCase() : '';
}

/** Validates incoming attachments against daemon extension, size, and duplicate rules. */
export function validateAttachmentFiles<T extends AttachmentLike>(
  existing: AttachmentLike[],
  incoming: T[],
): { accepted: T[]; errors: string[] } {
  const accepted: T[] = [];
  const errors: string[] = [];
  const seen = new Set(existing.map((file) => `${file.name}\0${file.size}`));

  for (const file of incoming) {
    const key = `${file.name}\0${file.size}`;
    if (seen.has(key)) {
      errors.push(`${file.name} is already attached.`);
      continue;
    }
    const ext = fileExtension(file.name);
    if (!ext || !ALLOWED_ATTACHMENT_EXTENSIONS.has(ext)) {
      errors.push(`${file.name} is not a supported file type.`);
      continue;
    }
    if (file.size === 0) {
      errors.push(`${file.name} is empty.`);
      continue;
    }
    if (file.size > MAX_ATTACHMENT_BYTES) {
      errors.push(`${file.name} exceeds the 15 MiB limit.`);
      continue;
    }
    seen.add(key);
    accepted.push(file);
  }

  return { accepted, errors };
}

/** Maps an attachment filename to its isolated FileView preview kind and language. */
export function attachmentPreviewKind(filename: string): { kind: string; language: string } {
  const ext = fileExtension(filename);
  if (ext === 'md') return { kind: 'markdown', language: 'markdown' };
  if (ext === 'png' || ext === 'jpg' || ext === 'jpeg' || ext === 'webp' || ext === 'gif') {
    return { kind: 'image', language: '' };
  }
  if (ext === 'pdf') return { kind: 'pdf', language: '' };
  if (ext === 'docx' || ext === 'pptx' || ext === 'xlsx') return { kind: 'document', language: '' };
  if (['mp4', 'mov', 'webm', 'mkv', 'avi'].includes(ext)) return { kind: 'video', language: '' };
  if (['mp3', 'wav', 'm4a', 'ogg', 'flac'].includes(ext)) return { kind: 'audio', language: '' };
  if (ext === 'json') return { kind: 'json', language: 'json' };
  if (ext === 'csv') return { kind: 'csv', language: 'csv' };
  return { kind: 'text', language: '' };
}

/** What Noyce read in a document, saved beside it for the agent. People see the document. */
const WORDS_FILE = '.noyce.md';

/** Splits `Attached files:` blocks (each a header plus contiguous `- <path>` lines) from message text. */
export function splitAttachmentsText(raw: string): { body: string; files: string[] } {
  const lines = raw.replace(/\r\n/g, '\n').split('\n');
  const files: string[] = [];
  const kept: string[] = [];
  let i = 0;
  while (i < lines.length) {
    if (lines[i] === 'Attached files:') {
      let j = i + 1;
      const blockFiles: string[] = [];
      while (j < lines.length && lines[j].startsWith('- ')) {
        const path = lines[j].slice(2).trim();
        if (!path) break;
        blockFiles.push(path);
        j++;
      }
      if (blockFiles.length > 0) {
        files.push(...blockFiles.filter((path) => !path.endsWith(WORDS_FILE)));
        if (kept.length > 0 && kept[kept.length - 1] === '' && (j >= lines.length || lines[j] === '')) {
          kept.pop();
        }
        if (kept.length === 0 && j < lines.length && lines[j] === '') {
          j++;
        }
        i = j;
        continue;
      }
    }
    kept.push(lines[i]);
    i++;
  }
  while (kept.length > 0 && kept[kept.length - 1] === '') kept.pop();
  return { body: kept.join('\n'), files };
}

/** Extracts unique attached workspace paths from conversation user messages. */
export function collectSessionSources(messages: { role: string; text: string }[], known: string[] = []): SessionSourceItem[] {
  const seen = new Set<string>();
  const items: SessionSourceItem[] = [];
  // `known`: those of the whole conversation, from the desktop; the messages here are its last page.
  for (const files of [known, ...messages.filter((it) => it.role === 'user').map((it) => splitAttachmentsText(it.text).files)]) {
    for (const path of files) {
      if (seen.has(path)) continue;
      seen.add(path);
      const name = path.split(/[\\/]/).pop() || path;
      items.push({ path, name, kind: attachmentPreviewKind(name).kind });
    }
  }
  return items;
}
