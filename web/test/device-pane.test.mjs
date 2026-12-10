import assert from 'node:assert/strict';
import test from 'node:test';
import { mapSurfacePointer, selectStreamMode, summarizeReadiness } from '../app-ui/ui/device-pane.mjs';

test('mapSurfacePointer maps client coordinates to device pixels and rejects outside', () => {
  const rect = { left: 100, top: 50, width: 200, height: 400 };
  assert.deepEqual(mapSurfacePointer(200, 250, rect, 1080, 1920), { x: 540, y: 960 });
  assert.equal(mapSurfacePointer(99, 250, rect, 1080, 1920), null);
  assert.equal(mapSurfacePointer(200, 460, rect, 1080, 1920), null);
});

test('selectStreamMode uses video only for local Android with WebCodecs and healthy stream', () => {
  assert.equal(selectStreamMode({ kind: 'android', isRemote: false, hasWebCodecs: true, streamFailed: false }), 'video');
  assert.equal(selectStreamMode({ kind: 'android', isRemote: true, hasWebCodecs: true, streamFailed: false }), 'frames');
  assert.equal(selectStreamMode({ kind: 'android', isRemote: false, hasWebCodecs: false, streamFailed: false }), 'frames');
  assert.equal(selectStreamMode({ kind: 'android', isRemote: false, hasWebCodecs: true, streamFailed: true }), 'frames');
  assert.equal(selectStreamMode({ kind: 'ios', isRemote: false, hasWebCodecs: true, streamFailed: false }), 'frames');
});

test('summarizeReadiness reports pending count and first fix', () => {
  const res = summarizeReadiness([
    { id: 'adb_found', label: 'ADB installed', state: 'ok' },
    { id: 'device_authorized', label: 'Authorized', state: 'failed', fix: 'Tap Allow on the phone.' },
  ]);
  assert.equal(res.allReady, false);
  assert.equal(res.pendingCount, 1);
  assert.equal(res.firstFix, 'Tap Allow on the phone.');
});
