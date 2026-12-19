import assert from 'node:assert/strict';
import test from 'node:test';
import { avcCodecFromConfig, createVideoChunker, streamFallbackNote, streamFallbackReason, mapSurfacePointer, selectStreamMode, summarizeReadiness } from '../app-ui/ui/device-pane.mjs';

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

// Builds a daemon stream packet: flags, width u32, height u32, pts u64 (all LE), payload.
function streamPacket(flags, pts, payload) {
  const buf = new ArrayBuffer(17 + payload.length);
  const view = new DataView(buf);
  view.setUint8(0, flags);
  view.setUint32(1, 1080, true);
  view.setUint32(5, 2340, true);
  view.setBigUint64(9, BigInt(pts), true);
  new Uint8Array(buf, 17).set(payload);
  return buf;
}

const SPS_PPS = [0, 0, 0, 1, 0x67, 0x64, 0x00, 0x20, 0xac, 0, 0, 0, 1, 0x68, 0xee, 0x3c, 0x80];
const IDR = [0, 0, 0, 1, 0x65, 0x88, 0x84];

test('avcCodecFromConfig reads profile, constraints and level from the SPS', () => {
  assert.equal(avcCodecFromConfig(new Uint8Array(SPS_PPS)), 'avc1.640020');
  assert.equal(avcCodecFromConfig(new Uint8Array([0, 0, 1, 0x67, 0x42, 0xc0, 0x1e])), 'avc1.42c01e');
  assert.equal(avcCodecFromConfig(new Uint8Array([0, 0, 0, 1, 0x68, 0xee])), null);
});

// Issue: the config packet (SPS/PPS) was decoded as a delta chunk; WebCodecs needs a key frame
// after configure(), so live video never started. The config now goes in front of the keyframe.
test('createVideoChunker configures from the config packet and prepends it to keyframes', () => {
  const next = createVideoChunker();
  assert.equal(next(streamPacket(2, 1, IDR)), null, 'no keyframe before a config packet');
  assert.deepEqual(next(streamPacket(1, 0, SPS_PPS)), { codec: 'avc1.640020' });
  assert.equal(next(streamPacket(0, 5, [0, 0, 0, 1, 0x41])), null, 'no delta before the first keyframe');
  const key = next(streamPacket(2, 10, IDR));
  assert.equal(key.chunk.type, 'key');
  assert.equal(key.chunk.timestamp, 10);
  assert.deepEqual([...key.chunk.data], [...SPS_PPS, ...IDR]);
  const delta = next(streamPacket(0, 20, [0, 0, 0, 1, 0x41]));
  assert.equal(delta.chunk.type, 'delta');
  assert.deepEqual([...delta.chunk.data], [0, 0, 0, 1, 0x41]);
  assert.equal(next(new ArrayBuffer(10)), null);
});

// Issue: the daemon said why live video stopped, but the pane dropped the reason.
test('streamFallbackReason keeps the daemon reason and ignores other messages', () => {
  assert.equal(streamFallbackReason('{"type":"fallback","reason":"Failed to push scrcpy-server: no space"}'), 'Failed to push scrcpy-server: no space');
  assert.equal(streamFallbackReason('{"type":"fallback"}'), 'The device stopped sending video.');
  assert.equal(streamFallbackReason('{"type":"control_error","message":"x"}'), null);
  assert.equal(streamFallbackReason('not json'), null);
});

test('the fallback note says why live video is unavailable, in one sentence', () => {
  assert.equal(
    streamFallbackNote('The connection to the video stream failed.'),
    'Live video unavailable: The connection to the video stream failed. Showing screenshots.',
  );
  assert.equal(streamFallbackNote('  '), 'Live video unavailable. Showing screenshots.');
});
