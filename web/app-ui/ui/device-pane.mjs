/** Pure helpers for the Device pane (pointer mapping, mode switching, readiness). */

/**
 * Maps a pointer position inside the rendered device surface to device pixel coordinates.
 * @param {number} clientX
 * @param {number} clientY
 * @param {{ left: number, top: number, width: number, height: number }} rect
 * @param {number} deviceWidth
 * @param {number} deviceHeight
 * @returns {{ x: number, y: number } | null}
 */
export function mapSurfacePointer(clientX, clientY, rect, deviceWidth, deviceHeight) {
  if (!rect || rect.width <= 0 || rect.height <= 0 || deviceWidth <= 0 || deviceHeight <= 0) {
    return null;
  }
  const rx = (clientX - rect.left) / rect.width;
  const ry = (clientY - rect.top) / rect.height;
  if (rx < 0 || rx > 1 || ry < 0 || ry > 1) return null;
  return {
    x: Math.min(deviceWidth - 1, Math.max(0, Math.round(rx * (deviceWidth - 1)))),
    y: Math.min(deviceHeight - 1, Math.max(0, Math.round(ry * (deviceHeight - 1)))),
  };
}

/**
 * Decides the live transport mode for a device.
 * Remote viewers and iOS Simulators always use screenshot frames.
 * @param {{ kind: 'android' | 'ios', isRemote: boolean, hasWebCodecs: boolean, streamFailed: boolean }} opts
 * @returns {'video' | 'frames'}
 */
export function selectStreamMode(opts) {
  if (opts.kind !== 'android' || opts.isRemote || !opts.hasWebCodecs || opts.streamFailed) {
    return 'frames';
  }
  return 'video';
}

/**
 * Summarizes readiness checklist items into wizard visibility and first actionable fix.
 * @param {Array<{ id: string, label: string, state: 'ok' | 'missing' | 'failed' | 'fallback', fix?: string }>} items
 * @returns {{ allReady: boolean, pendingCount: number, firstFix: string | null }}
 */
export function summarizeReadiness(items) {
  if (!Array.isArray(items) || items.length === 0) {
    return { allReady: false, pendingCount: 0, firstFix: null };
  }
  // A fallback that works (screenshots instead of video) is nothing for the user to fix.
  const pending = items.filter((item) => item.state !== 'ok' && item.state !== 'fallback');
  return {
    allReady: pending.length === 0,
    pendingCount: pending.length,
    firstFix: pending[0]?.fix ?? null,
  };
}

/**
 * Builds the WebCodecs codec string (`avc1.PPCCLL`) from the SPS in an Annex-B config packet.
 * @param {Uint8Array} config
 * @returns {string | null} null when the packet holds no SPS.
 */
export function avcCodecFromConfig(config) {
  for (let i = 0; i + 6 < config.length; i += 1) {
    if (config[i] === 0 && config[i + 1] === 0 && config[i + 2] === 1 && (config[i + 3] & 0x1f) === 7) {
      return `avc1.${[...config.subarray(i + 4, i + 7)].map((b) => b.toString(16).padStart(2, '0')).join('')}`;
    }
  }
  return null;
}

/**
 * Turns daemon stream packets (byte 0 flags: bit 0 config, bit 1 keyframe; pts u64 LE at 9;
 * payload from 17) into decoder input. A config packet yields `{ codec }` for configure();
 * frames yield `{ chunk }` with the config in front of every keyframe, because WebCodecs needs a
 * key frame carrying SPS/PPS after configure(). Frames that cannot decode yet yield null.
 * @returns {(buffer: ArrayBuffer) => { codec: string | null } | { chunk: { type: 'key' | 'delta', timestamp: number, data: Uint8Array } } | null}
 */
export function createVideoChunker() {
  let config = null;
  let needKey = true;
  return (buffer) => {
    if (!(buffer instanceof ArrayBuffer) || buffer.byteLength <= 17) return null;
    const view = new DataView(buffer);
    const flags = view.getUint8(0);
    const payload = new Uint8Array(buffer, 17);
    if (flags & 1) {
      config = payload.slice();
      needKey = true;
      return { codec: avcCodecFromConfig(config) };
    }
    const key = (flags & 2) !== 0;
    if (!config || (needKey && !key)) return null;
    let data = payload;
    if (key) {
      data = new Uint8Array(config.length + payload.length);
      data.set(config);
      data.set(payload, config.length);
      needKey = false;
    }
    return { chunk: { type: key ? 'key' : 'delta', timestamp: Number(view.getBigUint64(9, true)), data } };
  };
}

/**
 * Reads the daemon's text message on the video stream: the reason video stopped, or null.
 * @param {string} text
 * @returns {string | null}
 */
export function streamFallbackReason(text) {
  try {
    const msg = JSON.parse(text);
    if (msg?.type !== 'fallback') return null;
    return typeof msg.reason === 'string' && msg.reason ? msg.reason : 'The device stopped sending video.';
  } catch {
    return null;
  }
}

/**
 * The line the pane shows when live video fell back to screenshots.
 * @param {string} reason
 * @returns {string}
 */
export function streamFallbackNote(reason) {
  const why = String(reason || '').trim().replace(/[.\s]+$/, '');
  return why ? `Live video unavailable: ${why}. Showing screenshots.` : 'Live video unavailable. Showing screenshots.';
}
