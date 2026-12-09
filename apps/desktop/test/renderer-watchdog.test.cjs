'use strict';

const assert = require('node:assert/strict');
const { mkdtempSync, readFileSync, rmSync, existsSync } = require('node:fs');
const { tmpdir } = require('node:os');
const path = require('node:path');
const test = require('node:test');
const { watchRenderer, createFileLogger } = require('../dist/renderer-watchdog');

function harness(options = {}) {
  const handlers = {};
  const timers = [];
  const lines = [];
  let reloads = 0;
  let clock = 0;
  const contents = {
    destroyed: false,
    on: (event, fn) => { handlers[event] = fn; },
    isDestroyed() { return this.destroyed; },
    reload: () => { reloads += 1; },
  };
  watchRenderer(contents, {
    log: (line) => lines.push(line), now: () => clock,
    setTimer: (fn, ms) => { timers.push({ fn, ms, live: true }); return timers.length - 1; },
    clearTimer: (handle) => { timers[handle].live = false; },
    ...options,
  });
  return { handlers, timers, lines, contents, reloads: () => reloads, advance: (ms) => { clock += ms; } };
}

test('render-process-gone logs and reloads', () => {
  const h = harness();
  h.handlers['render-process-gone']({}, { reason: 'crashed', exitCode: 139 });
  assert.equal(h.reloads(), 1);
  assert.match(h.lines.join('\n'), /process gone \(crashed, exit code 139\)/);
});

test('a clean exit is logged but not reloaded', () => {
  const h = harness();
  h.handlers['render-process-gone']({}, { reason: 'clean-exit', exitCode: 0 });
  assert.equal(h.reloads(), 0);
});

test('unresponsive reloads only after the delay, and responsive cancels it', () => {
  const h = harness({ unresponsiveMs: 5000 });
  h.handlers.unresponsive();
  assert.equal(h.timers[0].ms, 5000);
  assert.equal(h.reloads(), 0);
  h.handlers.responsive();
  assert.equal(h.timers[0].live, false);
  h.handlers.unresponsive();
  h.timers[1].fn();
  assert.equal(h.reloads(), 1);
  assert.match(h.lines.join('\n'), /unresponsive, reloading in 5s/);
});

test('a reload loop is capped, then allowed again after the window', () => {
  const h = harness({ maxReloads: 2, windowMs: 1000 });
  for (let i = 0; i < 5; i++) h.handlers['render-process-gone']({}, { reason: 'crashed', exitCode: 1 });
  assert.equal(h.reloads(), 2);
  assert.match(h.lines.join('\n'), /not reloading again/);
  h.advance(1500);
  h.handlers['render-process-gone']({}, { reason: 'crashed', exitCode: 1 });
  assert.equal(h.reloads(), 3);
});

test('a destroyed window is never reloaded', () => {
  const h = harness();
  h.contents.destroyed = true;
  h.handlers['render-process-gone']({}, { reason: 'killed', exitCode: 9 });
  assert.equal(h.reloads(), 0);
});

test('the file logger writes timestamped lines, creates its folder and never throws', () => {
  const root = mkdtempSync(path.join(tmpdir(), 'noyce-log-'));
  try {
    const dir = path.join(root, 'logs');
    const log = createFileLogger(dir);
    log('hello');
    assert.match(readFileSync(path.join(dir, 'desktop.log'), 'utf8'), /^\d{4}-\d\d-\d\dT.* hello\n$/);
    const small = createFileLogger(dir, 10);
    small('rotate me');
    small('again');
    assert.ok(existsSync(path.join(dir, 'desktop.log.1')));
    assert.doesNotThrow(() => createFileLogger(path.join(root, 'logs', 'desktop.log', 'x'))('blocked'));
  } finally { rmSync(root, { recursive: true, force: true }); }
});

test('the default unresponsive delay is 30 seconds', () => {
  const h = harness();
  h.handlers.unresponsive();
  assert.equal(h.timers[0].ms, 30000);
});

test('a hidden window is not reloaded at the deadline, only once it is shown and still stuck', () => {
  let hidden = true;
  let shown = () => {};
  const h = harness({ visibility: { isHidden: () => hidden, onShown: (fn) => { shown = fn; } } });
  h.handlers.unresponsive();
  h.timers[0].fn();
  assert.equal(h.reloads(), 0);
  hidden = false;
  shown();
  assert.equal(h.reloads(), 1);
  shown();
  assert.equal(h.reloads(), 1);
});

test('a hidden window that recovers is never reloaded when shown', () => {
  let shown = () => {};
  const h = harness({ visibility: { isHidden: () => true, onShown: (fn) => { shown = fn; } } });
  h.handlers.unresponsive();
  h.timers[0].fn();
  h.handlers.responsive();
  shown();
  assert.equal(h.reloads(), 0);
});
