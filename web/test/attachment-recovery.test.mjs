import assert from 'node:assert/strict';
import test from 'node:test';
import { register } from 'node:module';
register('./ts-resolve-hook.mjs', import.meta.url);
const { withAttachments } = await import('../app-ui/ui/attachment-upload.ts');

globalThis.FileReader = class {
  readAsDataURL() { this.result = 'data:text/plain;base64,YQ=='; queueMicrotask(() => this.onload()); }
};

function fixture() {
  const listeners = new Set();
  const requests = [];
  const connection = { state: 'connecting', desktopId: 'one', onChange(fn) { listeners.add(fn); return () => listeners.delete(fn); } };
  const source = { connection, command: async (request) => {
    if (connection.state !== 'ready') throw new Error('not connected');
    requests.push(request);
    return { workspace_path: `/attachments/${requests.length}` };
  } };
  return { source, requests, listeners, ready() { connection.state = 'ready'; listeners.forEach((fn) => fn()); } };
}

test('selected files wait for recovery and retries reuse acknowledged uploads', async () => {
  const f = fixture();
  const files = [new File(['a'], 'one.txt'), new File(['a'], 'two.txt'), new File(['a'], 'three.txt')];
  const pending = withAttachments(f.source, 'chat', 'draft', files);
  await new Promise((r) => setTimeout(r, 10));
  assert.equal(f.requests.length, 0);
  f.ready();
  const message = await pending;
  assert.equal(f.requests.length, 3);
  assert.equal(await withAttachments(f.source, 'chat', 'draft', files), message);
  assert.equal(f.requests.length, 3);
  assert.equal(f.listeners.size, 0);
});

test('cancelling recovery never sends an upload later', async () => {
  const f = fixture();
  const controller = new AbortController();
  const pending = withAttachments(f.source, 'chat', 'draft', [new File(['a'], 'one.txt')], controller.signal);
  const rejected = assert.rejects(pending, /cancelled/);
  controller.abort();
  await rejected;
  f.ready();
  assert.equal(f.requests.length, 0);
  assert.equal(f.listeners.size, 0);
});

test('a different computer cannot receive the original computer\'s pending files', async () => {
  const f = fixture();
  const pending = withAttachments(f.source, 'chat', 'draft', [new File(['a'], 'one.txt')]);
  f.source.connection.desktopId = 'two';
  f.ready();
  await assert.rejects(pending, /computer changed/);
  assert.equal(f.requests.length, 0);
});

test('connection loss during an upload is reported without replaying it', async () => {
  const f = fixture();
  f.ready();
  f.source.command = async (request) => { f.requests.push(request); throw new Error('Connection lost'); };
  await assert.rejects(withAttachments(f.source, 'chat', 'draft', [new File(['a'], 'one.txt')]), /Connection lost/);
  f.ready();
  assert.equal(f.requests.length, 1);
});

test('a reconnect while reading a selected file waits before dispatch', async () => {
  const f = fixture();
  f.ready();
  const Reader = globalThis.FileReader;
  globalThis.FileReader = class extends Reader {
    readAsDataURL() {
      f.source.connection.state = 'connecting';
      setTimeout(() => f.ready(), 10);
      super.readAsDataURL();
    }
  };
  try {
    await withAttachments(f.source, 'chat', 'draft', [new File(['a'], 'one.txt')]);
    assert.equal(f.requests.length, 1);
  } finally { globalThis.FileReader = Reader; }
});
