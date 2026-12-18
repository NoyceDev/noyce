// Hybrid media controller in the status bar: uses Spotify Web API (Connect) when connected on
// desktop, and falls back to the local OS media session (SMTC / AppleScript / MPRIS) when
// disconnected, offline, idle, or on Remote phones.
import { useCallback, useEffect, useRef, useState, type CSSProperties, type ReactNode } from 'react';
import type { Source } from '../data/source';
import { Icon } from '../ui/Icon';
import { usePref } from '../ui/prefs';
import { usePopoverFocus } from '../ui/popover-focus';
import { Select, SelectOption } from '../ui/Select';
import { SpotifyArt } from '../ui/SpotifyArt';
import { SpotifyNowPlaying } from '../ui/SpotifyNowPlaying';
import { chooseMediaSource } from '../ui/spotify';
import { OPEN_SPOTIFY_PANE, type SpotifyController } from '../ui/useSpotify';
import { applyOptimisticMedia, clock, nextRepeat, type MediaNow, type MediaStatus } from './media-state';

export { clock, nextRepeat, type MediaNow, type MediaStatus };

const POLL_MS = 3000;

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

export function MediaPlayer({ source, spotify }: { source: Source; spotify: SpotifyController }) {
  const [enabled] = usePref('media-controls', true);
  const [status, setStatus] = useState<MediaStatus | null>(null);
  const [player, setPlayer] = useState<string>('');
  const [preferOs, setPreferOs] = useState(false);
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
  const spotifyConnected = spotify.connected === true;
  const spotifyPlayback = spotify.playback;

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

  useEffect(() => {
    if (!enabled) {
      setStatus(null);
      return;
    }
    let stop = false;
    const tick = () => {
      if (stop || document.visibilityState !== 'visible') return;
      void sendOs();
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
  }, [enabled, sendOs]);

  const mode = chooseMediaSource({ spotifyConnected, spotifyPlayback, osStatus: status, preferOs });
  // Without Premium Spotify refuses remote control; the system controls still work.
  const premiumMissing = /premium/i.test(spotify.error);
  useEffect(() => { if (premiumMissing) setPreferOs(true); }, [premiumMissing]);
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
    if (!open) return;
    const close = (e: Event) => {
      if (e instanceof KeyboardEvent ? e.key === 'Escape' : !box.current?.contains(e.target as Node)) setOpen(false);
    };
    window.addEventListener('pointerdown', close); window.addEventListener('keydown', close);
    return () => { window.removeEventListener('pointerdown', close); window.removeEventListener('keydown', close); };
  }, [open]);
  usePopoverFocus(open, () => box.current?.querySelector<HTMLElement>('.media-pane'));

  if (!enabled || mode === 'none') return null;

  if (mode === 'spotify') {
    const track = spotifyPlayback?.track ?? null;
    const playing = Boolean(spotifyPlayback?.is_playing);
    const title = track?.name ?? (spotify.starting ? 'Starting Spotify...' : 'Spotify');
    const artist = track?.artist ?? '';
    const label = track ? `${track.name}${track.artist ? ` by ${track.artist}` : ''}` : 'Spotify';
    const playPause = playing ? 'Pause' : 'Play';

    return (
      <div className="media" ref={box}>
        <button type="button" className="media-track" aria-haspopup="dialog" aria-expanded={open} aria-label={`${label}, on Spotify. Open the player.`} onClick={() => setOpen(!open)}>
          {track?.art_url ? <SpotifyArt source={source} url={track.art_url} className="media-art" /> : <Icon name="music" size={14} />}
          <Marquee dep={label} className="media-text">
            <span className="media-title">{title}</span>{artist && <span className="media-artist"> · {artist}</span>}
          </Marquee>
        </button>
        {track && <button type="button" className="status-icon-btn" aria-label="Previous track" onClick={() => void spotify.act('previous')}><Icon name="media-previous" size={14} /></button>}
        <button type="button" className="status-icon-btn" aria-label={playPause} disabled={spotify.starting} onClick={() => void (track ? spotify.act(playing ? 'pause' : 'play') : spotify.playHere())}><Icon name={playing ? 'media-pause' : 'media-play'} size={14} /></button>
        {track && <button type="button" className="status-icon-btn" aria-label="Next track" onClick={() => void spotify.act('next')}><Icon name="media-next" size={14} /></button>}
        {open && (
          <div className="menu media-pane" role="dialog" aria-label="Spotify player" tabIndex={-1}>
            <SpotifyNowPlaying source={source} spotify={spotify} compact />
            {spotify.error && <p className="media-error" role="alert">{spotify.error}</p>}
            <div className="sp-pop-foot">
              <button type="button" className="btn ghost sp-link" onClick={() => { setOpen(false); window.dispatchEvent(new Event(OPEN_SPOTIFY_PANE)); }}>Library and search</button>
              {status?.now && <button type="button" className="btn ghost sp-link" onClick={() => setPreferOs(true)}>Use system controls</button>}
            </div>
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
        <div className="menu media-pane" role="dialog" aria-label="Now playing" tabIndex={-1}>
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
