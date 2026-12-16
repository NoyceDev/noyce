import assert from 'node:assert/strict';
import test from 'node:test';

import { register } from 'node:module';

register('./ts-resolve-hook.mjs', import.meta.url);
const { parseHostCapabilities } = await import(new URL('../app-ui/data/host-selection.ts', import.meta.url));
const { RemoteLink } = await import(new URL('../app-ui/data/remote.ts', import.meta.url));
const { canUseTerminalPush, decodeTerminalBytes, startTerminalTransport } = await import(new URL('../app-ui/data/terminal-push.ts', import.meta.url));

test('capability negotiation enables terminal push only when advertised', () => {
  const newer = parseHostCapabilities({
    type: 'host_capabilities',
    platform: 'win32',
    arch: 'x64',
    features: { terminal: true, terminal_push: true },
  });
  const older = parseHostCapabilities({
    type: 'host_capabilities',
    platform: 'win32',
    arch: 'x64',
    features: { terminal: true },
  });
  const onTerminalOutput = () => () => {};

  assert.equal(canUseTerminalPush({ connection: { capabilities: newer }, onTerminalOutput }), true);
  assert.equal(canUseTerminalPush({ connection: { capabilities: older }, onTerminalOutput }), false);
  assert.equal(canUseTerminalPush({ connection: { capabilities: null }, onTerminalOutput }), false);
  assert.equal(canUseTerminalPush({ connection: { capabilities: newer } }), false);
});

test('decodeTerminalBytes decodes ASCII and binary non-UTF-8 bytes losslessly', () => {
  const bytes = new Uint8Array([0x00, 0xff, 0xfe, 0x1b, 0x5b, 0x33, 0x31, 0x6d, 0x80, 0x9f]);
  const b64 = Buffer.from(bytes).toString('base64');
  assert.deepEqual(decodeTerminalBytes(b64), bytes);
});

test('RemoteLink delivers terminal_output frames to onTerminalOutput subscribers', () => {
  const link = new RemoteLink();
  const received = [];
  const stop = link.onTerminalOutput((frame) => received.push(frame));

  link.deliver({ type: 'terminal_output', session_id: 's1', data_b64: 'aGVsbG8=' });
  link.deliver({ type: 'terminal_output', session_id: 123, data_b64: 'bad' });
  stop();
  link.deliver({ type: 'terminal_output', session_id: 's1', data_b64: 'd29ybGQ=' });

  assert.deepEqual(received, [{ session_id: 's1', data_b64: 'aGVsbG8=', cols: undefined, rows: undefined }]);
});

test('startTerminalTransport subscribes when terminal_push is supported and does not poll', async () => {
  const sent = [];
  const listeners = new Set();
  const written = [];
  const timers = [];
  const source = {
    connection: { capabilities: { platform: 'win32', arch: 'x64', features: { terminal: true, terminal_push: true } } },
    onTerminalOutput: (fn) => { listeners.add(fn); return () => listeners.delete(fn); },
    command: async (req) => {
      sent.push(req);
      if (req.type === 'terminal_screen') {
        return { type: 'terminal_screen', terminal_data: [65], cursor: 1, reset: true, cols: 80, rows: 24 };
      }
      return { type: `${req.type}_ack` };
    },
  };

  const transport = startTerminalTransport({
    source,
    sessionId: 's1',
    getSizing: () => ({ cols: 80, rows: 24 }),
    onFrame: (bytes, meta) => written.push({ bytes: Array.from(bytes), ...meta }),
    onError: () => {},
    schedulePoll: (fn, ms) => { timers.push(ms); return setTimeout(fn, ms); },
    clearPoll: (id) => clearTimeout(id),
  });

  await new Promise((r) => setTimeout(r, 15));
  assert.deepEqual(sent.map((r) => r.type), ['terminal_screen', 'terminal_subscribe']);
  assert.equal(timers.length, 0);

  for (const fn of listeners) fn({ session_id: 's1', data_b64: Buffer.from('hi').toString('base64') });
  for (const fn of listeners) fn({ session_id: 'other', data_b64: Buffer.from('no').toString('base64') });

  assert.deepEqual(written, [
    { bytes: [65], reset: true, cols: 80, rows: 24, resized: true },
    { bytes: [104, 105], reset: false, cols: undefined, rows: undefined },
  ]);

  transport.stop();
  assert.equal(sent.at(-1)?.type, 'terminal_unsubscribe');
  assert.equal(listeners.size, 0);
});

test('startTerminalTransport falls back to polling on older desktops without terminal_push', async () => {
  const sent = [];
  const timers = [];
  const source = {
    connection: { capabilities: { platform: 'win32', arch: 'x64', features: { terminal: true } } },
    onTerminalOutput: () => () => {},
    command: async (req) => {
      sent.push(req);
      return { type: 'terminal_screen', terminal_data: [66], cursor: 2, reset: false, cols: 80, rows: 24 };
    },
  };

  const transport = startTerminalTransport({
    source,
    sessionId: 's2',
    getSizing: () => ({ cols: 80, rows: 24 }),
    onFrame: () => {},
    onError: () => {},
    schedulePoll: (fn, ms) => { timers.push(ms); return setTimeout(fn, ms); },
    clearPoll: (id) => clearTimeout(id),
  });

  await new Promise((r) => setTimeout(r, 15));
  transport.stop();

  assert.deepEqual(sent.map((r) => r.type), ['terminal_screen']);
  assert.equal(timers.length, 1);
  assert.equal(timers[0], 350);
});

test('subscribe carries the screen cursor so output between the two is not lost, and reattach ends the old stream first', async () => {
  const sent = [];
  const source = {
    connection: { capabilities: { platform: 'linux', arch: 'x64', features: { terminal: true, terminal_push: true } } },
    onTerminalOutput: () => () => {},
    command: async (req) => {
      sent.push(req);
      return req.type === 'terminal_screen' ? { type: 'terminal_screen', terminal_data: [65], cursor: 42, reset: true } : { type: `${req.type}_ack` };
    },
  };
  const transport = startTerminalTransport({ source, sessionId: 's1', getSizing: () => ({}), onFrame: () => {}, onError: () => {} });
  await new Promise((r) => setTimeout(r, 15));
  assert.equal(sent.find((r) => r.type === 'terminal_subscribe').after, 42);
  sent.length = 0;
  transport.reattach();
  await new Promise((r) => setTimeout(r, 15));
  assert.deepEqual(sent.map((r) => r.type), ['terminal_unsubscribe', 'terminal_screen', 'terminal_subscribe']);
  assert.equal(sent.at(-1).after, 42);
  transport.stop();
});

test('typing makes a polling terminal read the echo at once, then quickly for a moment', async () => {
  let screens = 0;
  const timers = [];
  const source = {
    command: async () => { screens += 1; return { type: 'terminal_screen', terminal_data: [], cursor: screens }; },
  };
  const transport = startTerminalTransport({
    source,
    sessionId: 's3',
    getSizing: () => ({}),
    onFrame: () => {},
    onError: () => {},
    isHidden: () => false,
    schedulePoll: (fn, ms) => { timers.push(ms); return setTimeout(fn, ms * 1000); },
    clearPoll: (id) => clearTimeout(id),
  });
  await new Promise((r) => setTimeout(r, 10));
  assert.equal(screens, 1);
  assert.deepEqual(timers, [350]);
  transport.nudge();
  await new Promise((r) => setTimeout(r, 10));
  assert.equal(screens, 2, 'a nudge reads the screen at once');
  assert.equal(timers.at(-1), 40, 'then reads again soon while typing');
  transport.stop();
});
