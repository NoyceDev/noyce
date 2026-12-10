import type { MediaStatus } from '../shell/media-state';
import type { Source } from '../data/source';

const LAUNCH_WAIT_MS = 20000;

export interface SpotifyConfigPublic {
  client_id: string;
  preferred_device_id?: string | null;
  has_tokens: boolean;
  connected: boolean;
  redirect_uri: string;
}

export interface SpotifyDevice {
  id: string | null;
  name: string;
  type: string;
  is_active: boolean;
  is_restricted: boolean;
  volume_percent?: number | null;
  supports_volume: boolean;
}

export interface SpotifyTrack {
  id: string;
  uri: string;
  name: string;
  artist: string;
  album?: string | null;
  art_url?: string | null;
  duration_ms: number;
}

export interface SpotifyAlbum {
  id: string;
  uri: string;
  name: string;
  artist: string;
  art_url?: string | null;
}

export interface SpotifyPlaylist {
  id: string;
  uri: string;
  name: string;
  owner?: string | null;
  track_count?: number | null;
  art_url?: string | null;
}

export interface SpotifySearchResults {
  tracks: SpotifyTrack[];
  albums: SpotifyAlbum[];
  playlists: SpotifyPlaylist[];
}

export type SpotifyRepeatState = 'off' | 'track' | 'context';

export interface SpotifyPlaybackState {
  is_playing: boolean;
  progress_ms?: number | null;
  shuffle_state: boolean;
  repeat_state: SpotifyRepeatState;
  track?: SpotifyTrack | null;
  device?: SpotifyDevice | null;
}

export function isValidSpotifyClientId(value: string): boolean {
  return /^[A-Za-z0-9]{16,64}$/.test(value.trim());
}

export function spotifyArtProxyPath(url?: string | null): string | null {
  if (!url) return null;
  try {
    const parsed = new URL(url);
    if (parsed.protocol !== 'https:' || parsed.port || parsed.username || parsed.password) return null;
    const host = parsed.hostname.toLowerCase();
    const ok = host === 'i.scdn.co'
      || host === 'mosaic.scdn.co'
      || /^image-cdn-[a-z0-9-]+\.spotifycdn\.com$/.test(host);
    return ok ? `spotify/art?url=${encodeURIComponent(url)}` : null;
  } catch {
    return null;
  }
}

export function formatDurationMs(ms: number | null | undefined): string {
  if (ms == null || !Number.isFinite(ms) || ms < 0) return '0:00';
  const totalSeconds = Math.floor(ms / 1000);
  return `${Math.floor(totalSeconds / 60)}:${String(totalSeconds % 60).padStart(2, '0')}`;
}

export function chooseMediaSource({
  spotifyConnected,
  spotifyPlayback,
  osStatus,
  preferOs = false,
}: {
  spotifyConnected: boolean;
  spotifyPlayback: SpotifyPlaybackState | null;
  osStatus: MediaStatus | null;
  preferOs?: boolean;
}): 'spotify' | 'os' | 'none' {
  const hasSpotifyTrack = spotifyConnected && Boolean(spotifyPlayback?.track);
  const hasOsTrack = Boolean(osStatus?.now);
  if (preferOs && hasOsTrack) return 'os';
  if (hasSpotifyTrack) return 'spotify';
  if (hasOsTrack) return 'os';
  if (spotifyConnected) return 'spotify';
  return 'none';
}

export function desktopSpotifyBridge(): {
  openSpotify?: (uri?: string) => Promise<boolean>;
  browser?: { openExternal?: (url: string) => Promise<void> };
} | undefined {
  if (typeof window === 'undefined') return undefined;
  return (window as unknown as {
    noyceDesktop?: {
      openSpotify?: (uri?: string) => Promise<boolean>;
      browser?: { openExternal?: (url: string) => Promise<void> };
    };
  }).noyceDesktop;
}

/**
 * Plays on this computer's Spotify app, starting the app first when it is not running.
 * Answers what went wrong in plain words, or null when playback started.
 */
export async function playOnThisComputer(source: Pick<Source, 'command'>, extra: Record<string, unknown> = {}): Promise<string | null> {
  const ask = (more: Record<string, unknown>, timeoutMs = 15000) => source.command({ type: 'spotify', action: 'play_here', ...extra, ...more }, 'spotify', timeoutMs);
  try {
    if (!(await ask({})).needs_launch) return null;
    const open = desktopSpotifyBridge()?.openSpotify;
    if (!open) return 'Open the Spotify app on this computer, then press Play.';
    await open('spotify:');
    if (!(await ask({ wait_ms: LAUNCH_WAIT_MS }, LAUNCH_WAIT_MS + 10000)).needs_launch) return null;
    return 'Spotify did not start on this computer. Check that the Spotify app is installed, then try again.';
  } catch (e) {
    return e instanceof Error ? e.message : 'Spotify did not respond.';
  }
}
