import type { Connection, Source } from '../data/source';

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

export async function withAttachments(source: Source, chatId: string, text: string, files: File[], signal?: AbortSignal): Promise<string> {
  if (files.length === 0) return text;
  const paths: string[] = [];
  const host = source.connection?.desktopId;
  for (const file of files) {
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
  if (signal?.aborted) throw new Error('Upload cancelled.');
  const list = paths.map((p) => `- ${p}`).join('\n');
  return `${text || 'Take a look at the attached files.'}\n\nAttached files:\n${list}`;
}

