// The Spotify now-playing view shared by the status-bar popover and the Spotify pane.
import { useEffect, useState } from 'react';
import type { Source } from '../data/source';
import { Icon } from './Icon';
import { Select, SelectOption } from './Select';
import { SpotifyArt } from './SpotifyArt';
import { formatDurationMs } from './spotify';
import type { SpotifyController } from './useSpotify';

export function SpotifyNowPlaying({ source, spotify, compact = false }: { source: Source; spotify: SpotifyController; compact?: boolean }) {
  const { playback, devices, starting, act, cmd, playHere } = spotify;
  const track = playback?.track ?? null;
  const playing = Boolean(playback?.is_playing);
  const [seekAt, setSeekAt] = useState<number | null>(null);
  const [liked, setLiked] = useState<boolean | null>(null);
  const [, setTick] = useState(0);

  useEffect(() => {
    if (!playing) return;
    const id = window.setInterval(() => setTick((n) => n + 1), 500);
    return () => window.clearInterval(id);
  }, [playing]);

  const uri = track?.uri;
  useEffect(() => {
    setLiked(null);
    if (!uri) return;
    void cmd({ action: 'like_check', uri }).then((r) => { if (r && typeof r.saved === 'boolean') setLiked(r.saved); });
  }, [uri, cmd]);

  if (!track) {
    return (
      <div className="sp-empty">
        <div className="sp-empty-art" aria-hidden="true"><Icon name="music" size={28} /></div>
        <p className="sp-empty-title">Nothing playing</p>
        <p className="sub">Noyce starts Spotify on this computer and plays from where you left off.</p>
        <button type="button" className="btn primary" disabled={starting} onClick={() => void playHere()}>
          <Icon name="media-play" size={14} /> {starting ? 'Starting Spotify...' : 'Play on this computer'}
        </button>
      </div>
    );
  }

  const durationMs = track.duration_ms;
  const pos = seekAt ?? spotify.positionMs() ?? 0;
  const repeat = playback?.repeat_state ?? 'off';
  const device = playback?.device ?? null;
  const pickable = devices.filter((d) => d.id && !d.is_restricted);

  return (
    <div className={`sp-now${compact ? ' is-compact' : ''}`}>
      <SpotifyArt source={source} url={track.art_url} className="sp-art" />
      <div className="sp-meta">
        <div className="sp-meta-text">
          <div className="sp-title ellipsis" title={track.name}>{track.name}</div>
          <div className="sub ellipsis" title={track.artist}>{track.artist}</div>
        </div>
        {liked != null && (
          <button type="button" className="icon-btn sp-like" aria-label={liked ? 'Remove from Liked Songs' : 'Save to Liked Songs'} aria-pressed={liked}
            onClick={() => void cmd({ action: 'like_set', uri: track.uri, saved: !liked }).then((r) => { if (r && typeof r.saved === 'boolean') setLiked(r.saved); })}>
            <Icon name="heart" size={16} />
          </button>
        )}
      </div>
      {durationMs > 0 && (
        <div className="media-seek">
          <span className="sub">{formatDurationMs(pos)}</span>
          <input type="range" min={0} max={durationMs} step={1000} aria-label="Position in track" value={Math.round(pos)}
            onChange={(e) => setSeekAt(Number(e.target.value))}
            onPointerUp={() => { if (seekAt != null) { void act('seek', { position_ms: seekAt }); setSeekAt(null); } }}
            onKeyUp={() => { if (seekAt != null) { void act('seek', { position_ms: seekAt }); setSeekAt(null); } }} />
          <span className="sub">{formatDurationMs(durationMs)}</span>
        </div>
      )}
      <div className="media-pane-controls">
        <button type="button" className="btn ghost media-btn" aria-label="Shuffle" aria-pressed={Boolean(playback?.shuffle_state)} onClick={() => void act('shuffle', { on: !playback?.shuffle_state })}><Icon name="shuffle" size={16} /></button>
        <button type="button" className="btn ghost media-btn" aria-label="Previous track" onClick={() => void act('previous')}><Icon name="media-previous" size={18} /></button>
        <button type="button" className="btn primary media-btn media-pane-play" aria-label={playing ? 'Pause' : 'Play'} disabled={starting} onClick={() => void act(playing ? 'pause' : 'play')}><Icon name={playing ? 'media-pause' : 'media-play'} size={18} /></button>
        <button type="button" className="btn ghost media-btn" aria-label="Next track" onClick={() => void act('next')}><Icon name="media-next" size={18} /></button>
        <button type="button" className="btn ghost media-btn" aria-label={`Repeat: ${repeat === 'track' ? 'this track' : repeat === 'context' ? 'all' : 'off'}`} aria-pressed={repeat !== 'off'}
          onClick={() => void act('repeat', { mode: repeat === 'off' ? 'context' : repeat === 'context' ? 'track' : 'off' })}>
          <Icon name="repeat" size={16} />{repeat === 'track' && <span className="media-repeat-one" aria-hidden="true">1</span>}
        </button>
      </div>
      {device?.supports_volume && device.volume_percent != null && (
        <label className="sp-volume">
          <Icon name="volume" size={14} />
          <input key={device.id ?? device.name} type="range" min={0} max={100} aria-label="Volume" defaultValue={device.volume_percent}
            onPointerUp={(e) => void act('volume', { volume_percent: Number((e.target as HTMLInputElement).value) })}
            onKeyUp={(e) => void act('volume', { volume_percent: Number((e.target as HTMLInputElement).value) })} />
        </label>
      )}
      <div className="sp-device">
        <Icon name="speaker" size={14} />
        {pickable.length > 1 ? (
          <Select aria-label="Play on" value={device?.id || ''} onValueChange={(id) => void act('transfer', { device_id: id, play: true })}>
            {pickable.map((d) => <SelectOption key={d.id!} value={d.id!}>{d.name}</SelectOption>)}
          </Select>
        ) : (
          <span className="sub ellipsis">{device ? `Playing on ${device.name}` : 'Spotify'}</span>
        )}
      </div>
    </div>
  );
}
