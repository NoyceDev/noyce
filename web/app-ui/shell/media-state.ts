export interface MediaNow {
  player: string;
  player_name: string;
  title: string;
  artist: string;
  album: string;
  playing: boolean;
  position: number | null;
  duration: number | null;
  shuffle: boolean | null;
  repeat: 'off' | 'track' | 'list' | null;
  art: string | null;
  can_seek: boolean;
  can_play_pause: boolean;
  can_previous: boolean;
  can_next: boolean;
  volume?: number | null;
}

export interface MediaStatus {
  supported: boolean;
  players: { id: string; name: string }[];
  now: MediaNow | null;
}

/** `m:ss` for a number of seconds. */
export function clock(seconds: number | null): string {
  if (seconds == null || !Number.isFinite(seconds) || seconds < 0) return '0:00';
  const s = Math.floor(seconds);
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, '0')}`;
}

/** Next repeat setting when the button is pressed: off, then the list, then the track. */
export function nextRepeat(mode: MediaNow['repeat']): 'off' | 'track' | 'list' {
  return mode === 'off' || mode == null ? 'list' : mode === 'list' ? 'track' : 'off';
}

/** Applies an immediate optimistic update for responsive controls before the OS helper replies. */
export function applyOptimisticMedia(
  status: MediaStatus | null,
  extra: Record<string, unknown>,
  nowMs = Date.now(),
  readAtMs = nowMs,
): MediaStatus | null {
  if (!status?.now) return status;
  const cur = status.now;
  const elapsed = cur.position == null ? null
    : Math.min(cur.duration ?? Infinity, cur.position + (cur.playing ? Math.max(0, nowMs - readAtMs) / 1000 : 0));
  let next: MediaNow | null = null;
  switch (extra.action) {
    case 'play_pause':
      next = { ...cur, playing: !cur.playing, position: elapsed };
      break;
    case 'seek':
      if (typeof extra.position === 'number') next = { ...cur, position: extra.position };
      break;
    case 'shuffle':
      next = { ...cur, shuffle: Boolean(extra.on) };
      break;
    case 'repeat':
      if (extra.mode === 'off' || extra.mode === 'track' || extra.mode === 'list') {
        next = { ...cur, repeat: extra.mode };
      }
      break;
    default:
      break;
  }
  return next ? { ...status, now: next } : status;
}
