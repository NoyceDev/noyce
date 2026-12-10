// The website demo's Spotify: a made-up library that plays, skips, seeks and queues for one
// visit, answering in the shapes the desktop's `spotify` command uses. Covers are generated
// SVG data URLs, so the demo loads nothing from Spotify.

type Track = { id: string; uri: string; name: string; artist: string; album: string; art_url: string; duration_ms: number };

/** A gradient cover as an SVG data URL; `SpotifyArt` shows these directly. */
export function demoCover(hue: number): string {
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="300" height="300"><defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="hsl(${hue},55%,58%)"/><stop offset="1" stop-color="hsl(${(hue + 50) % 360},50%,26%)"/></linearGradient></defs><rect width="300" height="300" fill="url(#g)"/><circle cx="150" cy="150" r="68" fill="none" stroke="rgba(255,255,255,.32)" stroke-width="10"/></svg>`;
  return `data:image/svg+xml,${encodeURIComponent(svg)}`;
}

const track = (n: number, name: string, artist: string, album: string, seconds: number): Track =>
  ({ id: `demo${n}`, uri: `spotify:track:demo${n}`, name, artist, album, art_url: demoCover((n * 53) % 360), duration_ms: seconds * 1000 });

const TRACKS: Track[] = [
  track(1, 'Glass Harbor', 'The Lantern Club', 'Night Drive', 207),
  track(2, 'Low Orbit', 'Mira Vale', 'Satellites', 214),
  track(3, 'Paper Weather', 'North Arcade', 'Paper Weather', 221),
  track(4, 'Slow Signal', 'Ivo Brandt', 'Relay', 198),
  track(5, 'Quiet Engine', 'Lumen Park', 'Idle Hours', 243),
  track(6, 'Afterglow Loop', 'Sora Day', 'Afterglow', 189),
  track(7, 'Copper Lines', 'The Lantern Club', 'Night Drive', 230),
  track(8, 'Field Notes', 'Mira Vale', 'Satellites', 176),
];

const PLAYLISTS = [
  { id: 'focus', uri: 'spotify:playlist:demofocus', name: 'Deep Focus', owner: 'Spotify', track_count: 6, art_url: demoCover(250), tracks: [0, 2, 4, 5, 7, 3] },
  { id: 'late', uri: 'spotify:playlist:demolate', name: 'Late Night Coding', owner: 'You', track_count: 5, art_url: demoCover(300), tracks: [1, 6, 3, 0, 4] },
  { id: 'lofi', uri: 'spotify:playlist:demolofi', name: 'Lo-fi Beats', owner: 'Spotify', track_count: 4, art_url: demoCover(20), tracks: [5, 7, 2, 1] },
];

const DEVICES = [
  { id: 'demo-desktop', name: 'This computer', type: 'Computer', is_restricted: false, supports_volume: true },
  { id: 'demo-phone', name: 'Phone', type: 'Smartphone', is_restricted: false, supports_volume: true },
];

export class DemoSpotify {
  private order: number[] = TRACKS.map((_, i) => i);
  private at = 0;
  private playing = false;
  private positionMs = 74_000;
  private since = Date.now();
  private shuffle = false;
  private repeat: 'off' | 'track' | 'context' = 'off';
  private volume = 62;
  private device = 'demo-desktop';
  private started = false;
  private liked = new Set<string>(['demo1', 'demo3']);
  private queued: number[] = [];

  private position(): number {
    const ms = this.positionMs + (this.playing ? Date.now() - this.since : 0);
    const current = TRACKS[this.order[this.at]];
    if (ms < current.duration_ms) return ms;
    this.advance(1);
    return this.position();
  }

  private hold(): void { this.positionMs = this.playing ? this.position() : this.positionMs; this.since = Date.now(); }

  private advance(step: number): void {
    if (step > 0 && this.queued.length) {
      this.order.splice(this.at + 1, 0, this.queued.shift()!);
    }
    if (this.repeat !== 'track') this.at = (this.at + step + this.order.length) % this.order.length;
    this.positionMs = 0;
    this.since = Date.now();
  }

  private playIndexes(indexes: number[], start = 0): void {
    this.order = indexes;
    this.at = start;
    this.positionMs = 0;
    this.since = Date.now();
    this.playing = true;
    this.started = true;
  }

  private playback() {
    if (!this.started) return null;
    const device = DEVICES.find((d) => d.id === this.device)!;
    return {
      is_playing: this.playing,
      progress_ms: this.position(),
      shuffle_state: this.shuffle,
      repeat_state: this.repeat,
      track: TRACKS[this.order[this.at]],
      device: { ...device, is_active: true, volume_percent: this.volume },
    };
  }

  private upNext(): Track[] {
    const rest = [...this.order.slice(this.at + 1), ...this.order.slice(0, this.at)];
    return [...this.queued, ...rest].map((i) => TRACKS[i]);
  }

  /** The answer to a `spotify` command. Every answer reports a connected account. */
  command(request: Record<string, unknown>): Record<string, unknown> {
    const ok = { connected: true, ok: true };
    const uri = typeof request.uri === 'string' ? request.uri : '';
    const context = typeof request.context_uri === 'string' ? request.context_uri : '';
    switch (String(request.action || 'status')) {
      case 'status': return { connected: true, playback: this.playback() };
      case 'devices': return { connected: true, devices: DEVICES.map((d) => ({ ...d, is_active: this.started && d.id === this.device, volume_percent: this.volume })) };
      case 'play_here':
        this.device = 'demo-desktop';
        // falls through: playing here starts or resumes like Play.
      case 'play': {
        const playlist = PLAYLISTS.find((p) => p.uri === context);
        const single = TRACKS.findIndex((t) => t.uri === uri);
        if (playlist) this.playIndexes(playlist.tracks);
        else if (single >= 0) this.playIndexes(TRACKS.map((_, i) => i), single);
        else { this.since = Date.now(); this.playing = true; this.started = true; }
        return ok;
      }
      case 'pause': this.hold(); this.playing = false; return ok;
      case 'next': this.advance(1); return ok;
      case 'previous': if (this.position() > 3000) { this.positionMs = 0; this.since = Date.now(); } else this.advance(-1); return ok;
      case 'seek': this.positionMs = Math.max(0, Number(request.position_ms) || 0); this.since = Date.now(); return ok;
      case 'volume': this.volume = Math.min(100, Math.max(0, Number(request.volume_percent) || 0)); return ok;
      case 'shuffle': this.shuffle = request.on === true; return ok;
      case 'repeat': this.repeat = request.mode === 'track' ? 'track' : request.mode === 'context' ? 'context' : 'off'; return ok;
      case 'transfer': this.hold(); this.device = String(request.device_id || this.device); this.playing = request.play !== false; this.started = true; return ok;
      case 'queue': return { connected: true, currently_playing: this.playback()?.track ?? null, queue: this.upNext() };
      case 'queue_add': { const i = TRACKS.findIndex((t) => t.uri === uri); if (i >= 0) this.queued.push(i); return ok; }
      case 'playlists': return { connected: true, playlists: PLAYLISTS.map(({ tracks: _tracks, ...p }) => p) };
      case 'playlist_items': return { connected: true, tracks: (PLAYLISTS.find((p) => p.id === request.playlist_id)?.tracks ?? []).map((i) => TRACKS[i]) };
      case 'recent': return { connected: true, tracks: [TRACKS[3], TRACKS[6], TRACKS[1], TRACKS[5]] };
      case 'search': {
        const q = String(request.query || '').toLowerCase();
        const hit = (s: string) => s.toLowerCase().includes(q);
        return { connected: true, results: {
          tracks: TRACKS.filter((t) => hit(t.name) || hit(t.artist) || hit(t.album)),
          albums: [],
          playlists: PLAYLISTS.filter((p) => hit(p.name)).map(({ tracks: _tracks, ...p }) => p),
        } };
      }
      case 'like_check': return { connected: true, saved: this.liked.has(uri.replace('spotify:track:', '')) };
      case 'like_set': {
        const id = uri.replace('spotify:track:', '');
        if (request.saved === true) this.liked.add(id); else this.liked.delete(id);
        return { connected: true, saved: request.saved === true };
      }
      default: return ok;
    }
  }
}
