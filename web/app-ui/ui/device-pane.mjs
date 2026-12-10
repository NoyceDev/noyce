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
