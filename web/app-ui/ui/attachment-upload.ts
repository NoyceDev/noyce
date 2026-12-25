import type { Connection, Source } from '../data/source';
import { attachmentPreviewKind } from '../shell/sources';

// Keep the message body stable when a lost send receipt is retried with the same File objects.
const uploaded = new WeakMap<File, { source: Source; host: string | undefined; chat: string; paths: string[] }>();

function waitForConnection(connection: Connection | undefined, signal?: AbortSignal): Promise<void> {
  if (signal?.aborted) return Promise.reject(new Error('Upload cancelled.'));
  if (!connection || connection.state === 'ready') return Promise.resolve();
  return new Promise((resolve, reject) => {
    const finish = (error?: Error) => {
      clearTimeout(timer);
      unsubscribe();
      signal?.removeEventListener('abort', cancel);
      if (error) reject(error); else resolve();
    };
    const cancel = () => finish(new Error('Upload cancelled.'));
    const timer = setTimeout(() => finish(new Error('Your desktop is not connected. Reconnect, then retry; your draft and files are kept.')), 30000);
    const unsubscribe = connection.onChange(() => {
      if (connection.state === 'ready') finish();
      else if (['signed-out', 'no-desktop', 'approving'].includes(connection.state)) finish(new Error('Connect to your desktop, then retry.'));
    });
    signal?.addEventListener('abort', cancel, { once: true });
  });
}

export function readDataUrl(file: File): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(String(reader.result || ''));
    reader.onerror = () => reject(new Error(`${file.name} could not be read.`));
    reader.readAsDataURL(file);
  });
}

function abortable<T>(promise: Promise<T>, signal?: AbortSignal): Promise<T> {
  if (!signal) return promise;
  if (signal.aborted) return Promise.reject(new Error('Upload cancelled.'));
  return new Promise((resolve, reject) => {
    const onAbort = () => reject(new Error('Upload cancelled.'));
    signal.addEventListener('abort', onAbort, { once: true });
    promise.then(
      (value) => { signal.removeEventListener('abort', onAbort); resolve(value); },
      (err) => { signal.removeEventListener('abort', onAbort); reject(err); },
    );
  });
}

const WORDS = /\.(srt|vtt)$/i;

/** What `withAttachments` says while the desktop reads a video, as a `reading` event on its signal. */
export interface Reading { text: string; skip?: () => void; missing?: boolean }

/** Waits until the desktop has read a video or a recording, so the agent finds all of it at once. */
async function untilRead(source: Source, chatId: string, path: string, name: string, signal: AbortSignal): Promise<void> {
  const ask = (more = {}) => source.command({ type: 'read_media', session_id: chatId, path, ...more }, 'media', 30000);
  const say = (detail: Reading) => signal.dispatchEvent(new CustomEvent<Reading>('reading', { detail }));
  let skipped = false;
  let wake = () => {};
  const skip = () => { skipped = true; wake(); };
  while (!skipped) {
    let reply: Record<string, unknown>;
    try {
      reply = await abortable(ask(), signal);
    } catch (error) {
      if (signal.aborted) { void ask({ stop: true }).catch(() => undefined); throw error; }
      return; // The agent is told that it is still being read.
    }
    const now = reply.reading as { step: string; percent: number } | null;
    if (!now) {
      const missing = (reply.media as { info?: unknown; missing?: { text: string; commands: string[] }[] } | null);
      if (missing && !missing.info && missing.missing?.length) say({ missing: true, text: missing.missing.map((it) => [it.text, ...it.commands].join('\n')).join('\n') });
      return;
    }
    say({ text: `${name}: ${now.step}${now.percent ? `, ${now.percent}%` : ''}`, skip });
    await abortable(new Promise<void>((resolve) => { wake = resolve; setTimeout(resolve, 500); }), signal).catch(() => undefined);
  }
}

export async function withAttachments(source: Source, chatId: string, text: string, files: File[], signal?: AbortSignal): Promise<string> {
  if (files.length === 0) return text;
  const paths: string[] = [];
  const host = source.connection?.desktopId;
  // Subtitles first: they are looked for when their video is read.
  const order = [...files].sort((a, b) => Number(WORDS.test(b.name)) - Number(WORDS.test(a.name)));
  for (const file of order) {
    if (signal?.aborted) throw new Error('Upload cancelled.');
    await waitForConnection(source.connection, signal);
    if (source.connection?.desktopId !== host) throw new Error('The connected computer changed. Retry on the original computer.');
    const cached = uploaded.get(file);
    if (cached?.source === source && cached.host === host && cached.chat === chatId) { paths.push(...cached.paths); continue; }
    const dataUrl = await abortable(readDataUrl(file), signal);
    const data_base64 = dataUrl.split(',')[1] || '';
    // Reading a large file can outlast the foreground connection.
    await waitForConnection(source.connection, signal);
    if (source.connection?.desktopId !== host) throw new Error('The connected computer changed. Retry on the original computer.');
    const reply = await abortable(
      source.command({ type: 'upload_attachment', session_id: chatId, request_id: `a-${Date.now().toString(36)}-${paths.length}`, filename: file.name, mime_type: file.type, size: file.size, data_base64 }, 'attachment_ack', 120000),
      signal,
    );
    if (typeof reply.workspace_path !== 'string') throw new Error('The desktop did not confirm the uploaded file. Retry.');
    // For agents that cannot open it: a file of its words, or a picture of it.
    const saved = [reply.workspace_path, reply.picture_path, reply.text_path].filter((path) => typeof path === 'string');
    uploaded.set(file, { source, host, chat: chatId, paths: saved });
    paths.push(...saved);
  }
  if (signal) for (const file of order) {
    const [path] = uploaded.get(file)?.paths ?? [];
    if (!path || !['video', 'audio'].includes(attachmentPreviewKind(file.name).kind)) continue;
    // Stopped: sending it again reads it again, from a new copy.
    await untilRead(source, chatId, path, file.name, signal).catch((error) => { uploaded.delete(file); throw error; });
  }
  if (signal?.aborted) throw new Error('Upload cancelled.');
  const list = paths.map((p) => `- ${p}`).join('\n');
  return `${text || 'Take a look at the attached files.'}\n\nAttached files:\n${list}`;
}

