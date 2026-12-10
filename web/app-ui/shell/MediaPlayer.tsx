// Hybrid media controller in the status bar: uses Spotify Web API (Connect) when connected on
// desktop, and falls back to the local OS media session (SMTC / AppleScript / MPRIS) when
// disconnected, offline, idle, or on Remote phones.
import { useCallback, useEffect, useRef, useState, type CSSProperties, type ReactNode } from 'react';
import type { Source } from '../data/source';
import { Icon } from '../ui/Icon';
import { usePref } from '../ui/prefs';
import { Select, SelectOption } from '../ui/Select';
import { SpotifyArt } from '../ui/SpotifyArt';
import {
  chooseMediaSource,
  desktopSpotifyBridge,
  formatDurationMs,
  type SpotifyDevice,
  type SpotifyPlaybackState,
  type SpotifyPlaylist,
  type SpotifySearchResults,
  type SpotifyTrack,
} from '../ui/spotify';
import { applyOptimisticMedia, clock, nextRepeat, type MediaNow, type MediaStatus } from './media-state';

export { clock, nextRepeat, type MediaNow, type MediaStatus };

const POLL_MS = 3000;
type PopoverTab = 'now' | 'queue' | 'library';

function Marquee({ dep, className, title, children }: { dep: string; className?: string; title?: string; children: ReactNode }) {
  const box = useRef<HTMLSpanElement>(null);
  const inner = useRef<HTMLSpanElement>(null);
  const [shift, setShift] = useState(0);

  useEffect(() => {
    const el = box.current;
    const content = inner.current;
    if (!el || !content) return;
    const measure = () => setShift(Math.max(0, Math.ceil(content.scrollWidth - el.clientWidth)));
    measure();
    const ro = new ResizeObserver(measure);
    ro.observe(el);
    ro.observe(content);
    return () => ro.disconnect();
  }, [dep]);

  const style = shift > 0
    ? ({ '--media-shift': `-${shift}px`, '--media-duration': `${Math.max(4, shift / 24 + 2)}s` } as CSSProperties)
    : undefined;

  return (
    <span ref={box} className={`media-marquee${shift > 0 ? ' is-overflow' : ''}${className ? ` ${className}` : ''}`} title={title}>
      <span ref={inner} className="media-marquee-track" style={style}>{children}</span>
    </span>
  );
}

export function MediaPlayer({ source }: { source: Source }) {
  const [enabled] = usePref('media-controls', true);
  const [status, setStatus] = useState<MediaStatus | null>(null);
  const [player, setPlayer] = useState<string>('');
  const [spotifyConnected, setSpotifyConnected] = useState(false);
  const [spotifyPlayback, setSpotifyPlayback] = useState<SpotifyPlaybackState | null>(null);
  const [spotifyDevices, setSpotifyDevices] = useState<SpotifyDevice[]>([]);
  const [spotifyLiked, setSpotifyLiked] = useState<boolean | null>(null);
  const [spotifyQueue, setSpotifyQueue] = useState<SpotifyTrack[]>([]);
  const [spotifyPlaylists, setSpotifyPlaylists] = useState<SpotifyPlaylist[]>([]);
  const [spotifyRecent, setSpotifyRecent] = useState<SpotifyTrack[]>([]);
  const [spotifySearch, setSpotifySearch] = useState('');
  const [spotifyResults, setSpotifyResults] = useState<SpotifySearchResults | null>(null);
  const [preferOs, setPreferOs] = useState(false);
  const [tab, setTab] = useState<PopoverTab>('now');
  const [open, setOpen] = useState(false);
  const [error, setError] = useState('');
  const [seekAt, setSeekAt] = useState<number | null>(null);
  const [clockAt, setClockAt] = useState(() => Date.now());
  const readAt = useRef(Date.now());
  const seqRef = useRef(0);
  const refreshTimer = useRef<number | null>(null);
  const activePlayer = useRef('');
  activePlayer.current = player || status?.now?.player || '';
  const box = useRef<HTMLDivElement>(null);
  const isDesktopLocal = source.kind !== 'account';

  const sendOs = useCallback(async (extra: Record<string, unknown> = {}) => {
    const seq = ++seqRef.current;
    if (refreshTimer.current != null) {
      window.clearTimeout(refreshTimer.current);
      refreshTimer.current = null;
    }
    const isAction = typeof extra.action === 'string';
    if (isAction) {
      const nowMs = Date.now();
      setStatus((cur) => applyOptimisticMedia(cur, extra, nowMs, readAt.current));
      readAt.current = nowMs;
      setClockAt(nowMs);
    }
    try {
      const target = isAction ? (activePlayer.current || undefined) : (player || undefined);
      const r = await source.command({ type: 'media', player: target, ...extra }, 'media', 15000);
      if (seq !== seqRef.current) return;
      if (r.status) {
        setStatus(r.status as MediaStatus);
        readAt.current = Date.now();
      } else if (extra.action === 'next' || extra.action === 'previous') {
        refreshTimer.current = window.setTimeout(() => void sendOs(), 250);
      }
      setError('');
    } catch (e) {
      if (seq !== seqRef.current) return;
      if (isAction) {
        setError(e instanceof Error ? e.message : 'The player did not respond. Open it and try again.');
        void sendOs();
      }
    }
  }, [source, player]);

  const sendSpotify = useCallback(async (payload: Record<string, unknown>) => {
    if (!isDesktopLocal) return null;
    try {
      const r = await source.command({ type: 'spotify', ...payload }, 'spotify', 15000);
      if (typeof r.connected === 'boolean') setSpotifyConnected(r.connected);
      if ('playback' in r) setSpotifyPlayback((r.playback as SpotifyPlaybackState | null) ?? null);
      setError('');
      return r;
    } catch (e) {
      const msg = e instanceof Error ? e.message : 'Spotify request failed.';
      if (msg.toLowerCase().includes('premium')) setPreferOs(true);
      setError(msg);
      return null;
    }
  }, [source, isDesktopLocal]);

  useEffect(() => {
    if (!enabled) {
      setStatus(null);
      setSpotifyConnected(false);
      setSpotifyPlayback(null);
      return;
    }
    let stop = false;
    const tick = () => {
      if (stop || document.visibilityState !== 'visible') return;
      void sendOs();
      if (isDesktopLocal) {
        void source.command({ type: 'spotify', action: 'status' }, 'spotify', 15000).then((r) => {
          if (stop) return;
          setSpotifyConnected(Boolean(r.connected));
          setSpotifyPlayback((r.playback as SpotifyPlaybackState | null) ?? null);
        }).catch(() => undefined);
      }
    };
    tick();
    const id = window.setInterval(tick, POLL_MS);
    document.addEventListener('visibilitychange', tick);
    return () => {
      stop = true;
      window.clearInterval(id);
      if (refreshTimer.current != null) window.clearTimeout(refreshTimer.current);
      document.removeEventListener('visibilitychange', tick);
    };
  }, [enabled, sendOs, source, isDesktopLocal]);

  const mode = chooseMediaSource({ spotifyConnected, spotifyPlayback, osStatus: status, preferOs });
  const now = status?.now ?? null;

  useEffect(() => {
    if (!open) return;
    if ((mode === 'os' && now?.playing) || (mode === 'spotify' && spotifyPlayback?.is_playing)) {
      const id = window.setInterval(() => setClockAt(Date.now()), 500);
      return () => window.clearInterval(id);
    }
    return undefined;
  }, [open, mode, now?.playing, spotifyPlayback?.is_playing]);

  useEffect(() => {
    if (!open || mode !== 'spotify' || !isDesktopLocal) return;
    void sendSpotify({ action: 'devices' }).then((r) => {
      if (r && Array.isArray(r.devices)) setSpotifyDevices(r.devices as SpotifyDevice[]);
    });
    if (spotifyPlayback?.track?.uri) {
      void sendSpotify({ action: 'like_check', uri: spotifyPlayback.track.uri }).then((r) => {
        if (r && typeof r.saved === 'boolean') setSpotifyLiked(r.saved);
      });
    }
    if (tab === 'queue') {
      void sendSpotify({ action: 'queue' }).then((r) => {
        if (r && Array.isArray(r.queue)) setSpotifyQueue(r.queue as SpotifyTrack[]);
      });
    } else if (tab === 'library') {
      void sendSpotify({ action: 'playlists' }).then((r) => {
        if (r && Array.isArray(r.playlists)) setSpotifyPlaylists(r.playlists as SpotifyPlaylist[]);
      });
      void sendSpotify({ action: 'recent' }).then((r) => {
        if (r && Array.isArray(r.tracks)) setSpotifyRecent(r.tracks as SpotifyTrack[]);
      });
    }
  }, [open, mode, tab, isDesktopLocal, spotifyPlayback?.track?.uri, sendSpotify]);

  useEffect(() => {
    if (!open) return;
    const close = (e: Event) => {
      if (e instanceof KeyboardEvent ? e.key === 'Escape' : !box.current?.contains(e.target as Node)) setOpen(false);
    };
    window.addEventListener('pointerdown', close); window.addEventListener('keydown', close);
    return () => { window.removeEventListener('pointerdown', close); window.removeEventListener('keydown', close); };
  }, [open]);

  if (!enabled || mode === 'none') return null;

  if (mode === 'spotify') {
    const track = spotifyPlayback?.track ?? null;
    const playing = Boolean(spotifyPlayback?.is_playing);
    const title = track?.name ?? 'Spotify';
    const artist = track?.artist ?? (spotifyPlayback?.device?.name || 'Connected');
    const label = track ? `${track.name}${track.artist ? ` by ${track.artist}` : ''}` : 'Spotify Connect';
    const durationSec = track ? track.duration_ms / 1000 : null;
    const posSec = spotifyPlayback?.progress_ms != null ? spotifyPlayback.progress_ms / 1000 : null;
    const playPause = playing ? 'Pause' : 'Play';
    const repeat = spotifyPlayback?.repeat_state ?? 'off';

    const act = (action: string, extra: Record<string, unknown> = {}) => {
      void sendSpotify({ action, ...extra }).then(() => {
        window.setTimeout(() => void sendSpotify({ action: 'status' }), 200);
      });
    };

    return (
      <div className="media" ref={box}>
        <button type="button" className="media-track" aria-haspopup="dialog" aria-expanded={open} aria-label={`${label}, on Spotify. Open the player.`} onClick={() => setOpen(!open)}>
          {track?.art_url && <SpotifyArt source={source} url={track.art_url} className="media-art" />}
          <Marquee dep={label} className="media-text">
            <span className="media-title">{title}</span>{artist && <span className="media-artist"> · {artist}</span>}
          </Marquee>
        </button>
        <button type="button" className="status-icon-btn" aria-label="Previous track" onClick={() => act('previous')}><Icon name="media-previous" size={14} /></button>
        <button type="button" className="status-icon-btn" aria-label={playPause} onClick={() => act(playing ? 'pause' : 'play')}><Icon name={playing ? 'media-pause' : 'media-play'} size={14} /></button>
        <button type="button" className="status-icon-btn" aria-label="Next track" onClick={() => act('next')}><Icon name="media-next" size={14} /></button>
        {open && (
          <div className="menu media-pane" role="dialog" aria-label="Spotify player">
            <div role="tablist" aria-label="Player sections" style={{ display: 'flex', gap: 4, marginBottom: 4 }}>
              {(['now', 'queue', 'library'] as const).map((t) => (
                <button key={t} type="button" role="tab" aria-selected={tab === t} className={`btn ${tab === t ? 'primary' : 'ghost'}`} style={{ flex: 1, fontSize: 12, padding: '4px 6px' }} onClick={() => setTab(t)}>
                  {t === 'now' ? 'Now' : t === 'queue' ? 'Queue' : 'Library'}
                </button>
              ))}
            </div>

            {tab === 'now' && (
              <>
                {track?.art_url && <SpotifyArt source={source} url={track.art_url} className="media-pane-art" />}
                <div style={{ display: 'flex', alignItems: 'center', gap: 8 }}>
                  <div style={{ minWidth: 0, flex: 1 }}>
                    <Marquee dep={title} className="media-pane-title" title={title}>{title}</Marquee>
                    <Marquee dep={artist} className="media-pane-sub">{[track?.artist, track?.album].filter(Boolean).join(' · ') || 'Spotify Connect'}</Marquee>
                  </div>
                  {track && spotifyLiked != null && (
                    <button
                      type="button"
                      className="icon-btn"
                      aria-label={spotifyLiked ? 'Remove from Liked Songs' : 'Save to Liked Songs'}
                      aria-pressed={spotifyLiked}
                      onClick={() => void sendSpotify({ action: 'like_set', uri: track.uri, saved: !spotifyLiked }).then((r) => {
                        if (r && typeof r.saved === 'boolean') setSpotifyLiked(r.saved);
                      })}
                    >
                      <Icon name="heart" size={16} />
                    </button>
                  )}
                </div>
                {durationSec != null && durationSec > 0 && (
                  <div className="media-seek">
                    <span className="sub">{clock(seekAt ?? posSec)}</span>
                    <input
                      type="range" min={0} max={Math.round(durationSec)} step={1} aria-label="Position in track"
                      value={Math.round(seekAt ?? posSec ?? 0)}
                      onChange={(e) => setSeekAt(Number(e.target.value))}
                      onPointerUp={() => { if (seekAt != null) { act('seek', { position_ms: seekAt * 1000 }); setSeekAt(null); } }}
                      onKeyUp={() => { if (seekAt != null) { act('seek', { position_ms: seekAt * 1000 }); setSeekAt(null); } }}
                    />
                    <span className="sub">{clock(durationSec)}</span>
                  </div>
                )}
                <div className="media-pane-controls">
                  <button type="button" className="btn ghost media-btn" aria-label="Shuffle" aria-pressed={Boolean(spotifyPlayback?.shuffle_state)} onClick={() => act('shuffle', { on: !spotifyPlayback?.shuffle_state })}><Icon name="shuffle" size={16} /></button>
                  <button type="button" className="btn ghost media-btn" aria-label="Previous track" onClick={() => act('previous')}><Icon name="media-previous" size={18} /></button>
                  <button type="button" className="btn primary media-btn media-pane-play" aria-label={playPause} onClick={() => act(playing ? 'pause' : 'play')}><Icon name={playing ? 'media-pause' : 'media-play'} size={18} /></button>
                  <button type="button" className="btn ghost media-btn" aria-label="Next track" onClick={() => act('next')}><Icon name="media-next" size={18} /></button>
                  <button type="button" className="btn ghost media-btn" aria-label={`Repeat: ${repeat}`} aria-pressed={repeat !== 'off'} onClick={() => act('repeat', { mode: repeat === 'off' ? 'context' : repeat === 'context' ? 'track' : 'off' })}>
                    <Icon name="repeat" size={16} />{repeat === 'track' && <span className="media-repeat-one" aria-hidden="true">1</span>}
                  </button>
                </div>
                {spotifyPlayback?.device?.supports_volume && spotifyPlayback.device.volume_percent != null && (
                  <label style={{ display: 'flex', alignItems: 'center', gap: 8 }}>
                    <Icon name="volume" size={14} />
                    <input
                      type="range" min={0} max={100} aria-label="Volume"
                      defaultValue={spotifyPlayback.device.volume_percent}
                      onPointerUp={(e) => act('volume', { volume_percent: Number((e.target as HTMLInputElement).value) })}
                      onKeyUp={(e) => act('volume', { volume_percent: Number((e.target as HTMLInputElement).value) })}
                      style={{ flex: 1 }}
                    />
                  </label>
                )}
                {spotifyDevices.length > 0 ? (
                  <div className="media-player-pick">
                    <span className="sub">Device</span>
                    <Select aria-label="Spotify Connect device" value={spotifyPlayback?.device?.id || ''} onValueChange={(id) => act('transfer', { device_id: id, play: true })}>
                      {spotifyDevices.filter((d) => d.id).map((d) => <SelectOption key={d.id!} value={d.id!}>{d.name}</SelectOption>)}
                    </Select>
                  </div>
                ) : desktopSpotifyBridge()?.openSpotify && (
                  <button type="button" className="btn" onClick={() => void desktopSpotifyBridge()?.openSpotify?.('spotify:')}>Open Spotify app</button>
                )}
              </>
            )}

            {tab === 'queue' && (
              <div style={{ maxHeight: 220, overflowY: 'auto', display: 'flex', flexDirection: 'column', gap: 4 }}>
                {spotifyQueue.length === 0 ? <p className="sub">Queue is empty.</p> : spotifyQueue.slice(0, 15).map((t, i) => (
                  <button key={`${t.uri}-${i}`} type="button" className="btn ghost" style={{ justifyContent: 'space-between', textAlign: 'left', padding: '4px 6px' }} onClick={() => act('play', { uri: t.uri })}>
                    <span className="ellipsis">{t.name} · <span className="sub">{t.artist}</span></span>
                    <span className="sub">{formatDurationMs(t.duration_ms)}</span>
                  </button>
                ))}
              </div>
            )}

            {tab === 'library' && (
              <div style={{ maxHeight: 240, overflowY: 'auto', display: 'flex', flexDirection: 'column', gap: 6 }}>
                <form onSubmit={(e) => {
                  e.preventDefault();
                  const q = spotifySearch.trim();
                  if (!q) { setSpotifyResults(null); return; }
                  void sendSpotify({ action: 'search', query: q }).then((r) => {
                    if (r && r.results) setSpotifyResults(r.results as SpotifySearchResults);
                  });
                }} style={{ display: 'flex', gap: 4 }}>
                  <input type="search" className="input" aria-label="Search Spotify" placeholder="Search..." value={spotifySearch} onChange={(e) => setSpotifySearch(e.target.value)} style={{ flex: 1 }} />
                  <button type="submit" className="btn">Go</button>
                </form>
                {spotifyResults?.tracks.slice(0, 5).map((t) => (
                  <button key={t.uri} type="button" className="btn ghost" style={{ justifyContent: 'flex-start', textAlign: 'left', padding: '4px 6px' }} onClick={() => act('play', { uri: t.uri })}>
                    <span className="ellipsis">{t.name} · <span className="sub">{t.artist}</span></span>
                  </button>
                ))}
                {!spotifyResults && (
                  <>
                    <div className="sub">Playlists</div>
                    {spotifyPlaylists.slice(0, 6).map((pl) => (
                      <button key={pl.id} type="button" className="btn ghost" style={{ justifyContent: 'flex-start', textAlign: 'left', padding: '4px 6px' }} onClick={() => act('play', { context_uri: pl.uri })}>
                        <span className="ellipsis">{pl.name}</span>
                      </button>
                    ))}
                    <div className="sub">Recent</div>
                    {spotifyRecent.slice(0, 5).map((t, i) => (
                      <button key={`${t.uri}-${i}`} type="button" className="btn ghost" style={{ justifyContent: 'flex-start', textAlign: 'left', padding: '4px 6px' }} onClick={() => act('play', { uri: t.uri })}>
                        <span className="ellipsis">{t.name} · <span className="sub">{t.artist}</span></span>
                      </button>
                    ))}
                  </>
                )}
              </div>
            )}

            {error && <p className="media-error" role="alert">{error}</p>}
            {status?.now && (
              <button type="button" className="btn ghost" style={{ fontSize: 11, alignSelf: 'flex-start', padding: '2px 6px' }} onClick={() => setPreferOs(true)}>
                Use OS media controls
              </button>
            )}
          </div>
        )}
      </div>
    );
  }

  if (!now) return null;
  const position = now.position == null ? null
    : Math.min(now.duration ?? Infinity, now.position + (now.playing ? Math.max(0, clockAt - readAt.current) / 1000 : 0));
  const label = `${now.title}${now.artist ? ` by ${now.artist}` : ''}`;
  const subtitle = [now.artist, now.album].filter(Boolean).join(' · ') || now.player_name;
  const playPause = now.playing ? 'Pause' : 'Play';

  return (
    <div className="media" ref={box}>
      <button type="button" className="media-track" aria-haspopup="dialog" aria-expanded={open} aria-label={`${label}, in ${now.player_name}. Open the player.`} onClick={() => setOpen(!open)}>
        {now.art && <img className="media-art" src={now.art} alt="" />}
        <Marquee dep={label} className="media-text">
          <span className="media-title">{now.title}</span>{now.artist && <span className="media-artist"> · {now.artist}</span>}
        </Marquee>
      </button>
      {now.can_previous !== false && <button type="button" className="status-icon-btn" aria-label="Previous track" onClick={() => sendOs({ action: 'previous' })}><Icon name="media-previous" size={14} /></button>}
      {now.can_play_pause !== false && <button type="button" className="status-icon-btn" aria-label={playPause} onClick={() => sendOs({ action: 'play_pause' })}><Icon name={now.playing ? 'media-pause' : 'media-play'} size={14} /></button>}
      {now.can_next !== false && <button type="button" className="status-icon-btn" aria-label="Next track" onClick={() => sendOs({ action: 'next' })}><Icon name="media-next" size={14} /></button>}
      {open && (
        <div className="menu media-pane" role="dialog" aria-label="Now playing">
          {now.art && <img className="media-pane-art" src={now.art} alt="" />}
          <Marquee dep={now.title} className="media-pane-title" title={now.title}>{now.title}</Marquee>
          <Marquee dep={subtitle} className="media-pane-sub">{subtitle}</Marquee>
          {now.duration != null && (
            <div className="media-seek">
              <span className="sub">{clock(seekAt ?? position)}</span>
              {now.can_seek ? (
                <input
                  type="range" min={0} max={Math.round(now.duration)} step={1} aria-label="Position in track"
                  value={Math.round(seekAt ?? position ?? 0)}
                  onChange={(e) => setSeekAt(Number(e.target.value))}
                  onPointerUp={() => { if (seekAt != null) { void sendOs({ action: 'seek', position: seekAt }); setSeekAt(null); } }}
                  onKeyUp={() => { if (seekAt != null) { void sendOs({ action: 'seek', position: seekAt }); setSeekAt(null); } }}
                />
              ) : (
                <progress className="media-progress" value={Math.round(position ?? 0)} max={Math.round(now.duration)} aria-label="Position in track" />
              )}
              <span className="sub">{clock(now.duration)}</span>
            </div>
          )}
          <div className="media-pane-controls">
            {now.shuffle != null && <button type="button" className="btn ghost media-btn" aria-label="Shuffle" aria-pressed={now.shuffle} onClick={() => sendOs({ action: 'shuffle', on: !now.shuffle })}><Icon name="shuffle" size={16} /></button>}
            {now.can_previous !== false && <button type="button" className="btn ghost media-btn" aria-label="Previous track" onClick={() => sendOs({ action: 'previous' })}><Icon name="media-previous" size={18} /></button>}
            {now.can_play_pause !== false && <button type="button" className="btn primary media-btn media-pane-play" aria-label={playPause} onClick={() => sendOs({ action: 'play_pause' })}><Icon name={now.playing ? 'media-pause' : 'media-play'} size={18} /></button>}
            {now.can_next !== false && <button type="button" className="btn ghost media-btn" aria-label="Next track" onClick={() => sendOs({ action: 'next' })}><Icon name="media-next" size={18} /></button>}
            {now.repeat != null && (
              <button type="button" className="btn ghost media-btn" aria-label={`Repeat: ${now.repeat === 'track' ? 'this track' : now.repeat === 'list' ? 'all' : 'off'}`} aria-pressed={now.repeat !== 'off'} onClick={() => sendOs({ action: 'repeat', mode: nextRepeat(now.repeat) })}>
                <Icon name="repeat" size={16} />{now.repeat === 'track' && <span className="media-repeat-one" aria-hidden="true">1</span>}
              </button>
            )}
          </div>
          {now.volume != null && (
            <label style={{ display: 'flex', alignItems: 'center', gap: 8 }}>
              <Icon name="volume" size={14} />
              <input
                type="range" min={0} max={100} aria-label="Volume"
                defaultValue={now.volume}
                onPointerUp={(e) => void sendOs({ action: 'volume', volume: Number((e.target as HTMLInputElement).value) })}
                onKeyUp={(e) => void sendOs({ action: 'volume', volume: Number((e.target as HTMLInputElement).value) })}
                style={{ flex: 1 }}
              />
            </label>
          )}
          {status && status.players.length > 1 && (
            <div className="media-player-pick">
              <span className="sub">Player</span>
              <Select aria-label="Player" value={player || now.player} onValueChange={setPlayer}>
                {status.players.map((p) => <SelectOption key={p.id} value={p.id}>{p.name}</SelectOption>)}
              </Select>
            </div>
          )}
          {error && <p className="media-error" role="alert">{error}</p>}
          {preferOs && spotifyConnected && (
            <button type="button" className="btn ghost" style={{ fontSize: 11, alignSelf: 'flex-start', padding: '2px 6px' }} onClick={() => setPreferOs(false)}>
              Switch back to Spotify
            </button>
          )}
          <p className="media-note">From your computer's media controls. Turn this off in Settings, Appearance.</p>
        </div>
      )}
    </div>
  );
}
