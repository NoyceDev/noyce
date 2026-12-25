// Every format Noyce reads, written by crates/core/src/file_formats.rs.
import formats from '../../file-formats.json' with { type: 'json' };

export const MAX_ATTACHMENT_BYTES = 15 * 1024 * 1024;

const KINDS = new Map(formats.flatMap((it) => it.extensions.map((extension) => [extension, it.kind] as const)));
export const ALLOWED_ATTACHMENT_EXTENSIONS = new Set(KINDS.keys());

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
  const kind = KINDS.get(ext) ?? 'text';
  const language = kind === 'markdown' || kind === 'json' || kind === 'csv' ? kind : kind === 'code' ? ext.replace('yml', 'yaml').replace(/^htm$/, 'html') : '';
  return { kind, language };
}

/** Whether browsers draw this picture; the others the desktop makes a PNG or JPEG of. */
export const browserDraws = (filename: string) => !/\.(heic|heif|tiff?)$/i.test(filename);

/** What Noyce saves beside a file for the agent: its words, or a picture it can open. People see the file. */
const MADE_FILE = /\.noyce\.(md|png|jpg)$/;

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
        files.push(...blockFiles.filter((path) => !MADE_FILE.test(path)));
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
