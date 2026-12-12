// One Spotify controller for the status-bar player and the Spotify pane. When nothing is
// playing on a device Noyce can reach, Play starts the Spotify app on this computer and
// moves playback to it; the daemon picks the device (`play_here`).
import { useCallback, useEffect, useRef, useState } from 'react';
import { commandReply, type Reply, type Source } from '../data/source';
import { playOnThisComputer, type SpotifyDevice, type SpotifyPlaybackState } from './spotify';

export const OPEN_SPOTIFY_PANE = 'noyce:open-spotify-pane';

export interface SpotifyController {
  connected: boolean | null;
  playback: SpotifyPlaybackState | null;
  /** Milliseconds into the track now, counting time since the last read while playing. */
  positionMs: () => number | null;
  devices: SpotifyDevice[];
  error: string;
  starting: boolean;
  cmd: (payload: Record<string, unknown>, timeoutMs?: number) => Promise<Reply | null>;
  act: (action: string, extra?: Record<string, unknown>) => Promise<void>;
  playHere: (extra?: Record<string, unknown>) => Promise<void>;
  refresh: () => Promise<void>;
  refreshDevices: () => Promise<void>;
}

export function useSpotify(source: Source, { enabled = true, pollMs = 3000 }: { enabled?: boolean; pollMs?: number } = {}): SpotifyController {
  const [connected, setConnected] = useState<boolean | null>(null);
  const [playback, setPlayback] = useState<SpotifyPlaybackState | null>(null);
  const [devices, setDevices] = useState<SpotifyDevice[]>([]);
  const [error, setError] = useState('');
  const [starting, setStarting] = useState(false);
  const readAt = useRef(Date.now());

  const raw = useCallback(async (payload: Record<string, unknown>, timeoutMs = 15000) => {
    const r = await source.command({ type: 'spotify', ...payload }, 'spotify', timeoutMs);
    if (typeof r.connected === 'boolean') setConnected(r.connected);
    if ('playback' in r) {
      setPlayback((r.playback as SpotifyPlaybackState | null) ?? null);
      readAt.current = Date.now();
    }
    return r;
  }, [source]);

  const cmd = useCallback(async (payload: Record<string, unknown>, timeoutMs?: number) => {
    try {
      const r = await raw(payload, timeoutMs);
      setError('');
      return r;
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Spotify did not respond.');
      return null;
    }
  }, [raw]);

  const refresh = useCallback(async () => { await cmd({ action: 'status' }); }, [cmd]);
  const refreshDevices = useCallback(async () => {
    const r = await cmd({ action: 'devices' });
    if (r && Array.isArray(r.devices)) setDevices(r.devices as SpotifyDevice[]);
  }, [cmd]);

  const playHere = useCallback(async (extra: Record<string, unknown> = {}) => {
    setStarting(true);
    setError('');
    try {
      const failure = await playOnThisComputer(source, extra);
      if (failure) setError(failure);
    } finally {
      setStarting(false);
      window.setTimeout(() => { void refresh(); void refreshDevices(); }, 400);
    }
  }, [source, refresh, refreshDevices]);

  const act = useCallback(async (action: string, extra: Record<string, unknown> = {}) => {
    try {
      await raw({ action, ...extra });
      setError('');
    } catch (e) {
      // Play with no active device: start Spotify here instead of failing.
      if (action === 'play' && commandReply(e)?.kind === 'no_active_device') return playHere(extra);
      setError(e instanceof Error ? e.message : 'Spotify did not respond.');
    }
    window.setTimeout(() => void refresh(), 250);
  }, [raw, refresh, playHere]);

  useEffect(() => {
    if (!enabled) return;
    let stop = false;
    let inFlight = false;
    const tick = () => {
      if (stop || document.visibilityState !== 'visible' || inFlight) return;
      inFlight = true;
      void raw({ action: 'status' })
        .catch((e) => setError(e instanceof Error ? e.message : 'Spotify did not respond.'))
        .finally(() => { inFlight = false; });
    };
    tick();
    void refreshDevices();
    const id = window.setInterval(tick, pollMs);
    document.addEventListener('visibilitychange', tick);
    return () => { stop = true; window.clearInterval(id); document.removeEventListener('visibilitychange', tick); };
  }, [enabled, pollMs, raw, refreshDevices]);

  const positionMs = useCallback(() => {
    const base = playback?.progress_ms;
    if (base == null) return null;
    const elapsed = playback?.is_playing ? Date.now() - readAt.current : 0;
    return Math.min(playback?.track?.duration_ms ?? Infinity, base + elapsed);
  }, [playback]);

  return { connected, playback, positionMs, devices, error, starting, cmd, act, playHere, refresh, refreshDevices };
}
