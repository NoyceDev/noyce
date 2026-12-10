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

test('summarizeReadiness does not count a working fallback as a problem', () => {
  const res = summarizeReadiness([
    { id: 'capture_ok', label: 'Screen capture ready', state: 'ok' },
    { id: 'stream_ok', label: 'Live video stream', state: 'fallback', fix: 'Video is not running, so the pane shows screenshots instead.' },
  ]);
  assert.equal(res.allReady, true);
  assert.equal(res.pendingCount, 0);
});

test('Device pane is persisted and restored with the workspace resources', async () => {
  const { readFileSync } = await import('node:fs');
  const src = readFileSync(new URL('../app-ui/screens/Chat.tsx', import.meta.url), 'utf8');
  assert.match(src, /if \(stored\.device === true\) setDevicePaneOpen\(true\)/);
  assert.match(src, /spotify: spotifyPaneOpen, device: devicePaneOpen \}/);
  assert.match(src, /spotifyPaneOpen, devicePaneOpen, restoringResources, resourceKey\]/);
  assert.match(src, /id: 'device-open-pane', title: 'Device: Open pane'/);
});
