export const MAX_ATTACHMENT_BYTES = 15 * 1024 * 1024;

export const ALLOWED_ATTACHMENT_EXTENSIONS = new Set([
  'png', 'jpg', 'jpeg', 'webp', 'gif', 'txt', 'md', 'log', 'json', 'csv', 'pdf',
]);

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
  if (ext === 'json') return { kind: 'json', language: 'json' };
  if (ext === 'csv') return { kind: 'csv', language: 'csv' };
  return { kind: 'text', language: '' };
}

/** Extracts unique attached workspace paths from conversation user messages. */
export function collectSessionSources(messages: { role: string; text: string }[]): SessionSourceItem[] {
  const seen = new Set<string>();
  const items: SessionSourceItem[] = [];
  for (const message of messages) {
    if (message.role !== 'user') continue;
    const marker = message.text.lastIndexOf('\n\nAttached files:\n');
    if (marker < 0) continue;
    const lines = message.text.slice(marker + 18).split('\n');
    for (const line of lines) {
      const path = line.replace(/^- /, '').trim();
      if (!path || seen.has(path)) continue;
      seen.add(path);
      const name = path.split(/[\\/]/).pop() || path;
      items.push({ path, name, kind: attachmentPreviewKind(name).kind });
    }
  }
  return items;
}
