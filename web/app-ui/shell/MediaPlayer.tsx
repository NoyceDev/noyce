// What the computer is playing, from the OS media controls, in the status bar. The daemon reads
// and controls the players; this only shows the state and sends button presses. On a phone it
// controls the desktop it is connected to.
import { useCallback, useEffect, useRef, useState } from 'react';
import type { Source } from '../data/source';
import { Icon } from '../ui/Icon';
import { usePref } from '../ui/prefs';
import { Select, SelectOption } from '../ui/Select';

export interface MediaNow {
  player: string; player_name: string; title: string; artist: string; album: string; playing: boolean;
  position: number | null; duration: number | null; shuffle: boolean | null; repeat: 'off' | 'track' | 'list' | null;
  art: string | null; can_seek: boolean;
}
export interface MediaStatus { supported: boolean; players: { id: string; name: string }[]; now: MediaNow | null }

const POLL_MS = 3000;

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

export function MediaPlayer({ source }: { source: Source }) {
  const [enabled] = usePref('media-controls', true);
  const [status, setStatus] = useState<MediaStatus | null>(null);
  const [player, setPlayer] = useState<string>('');
  const [open, setOpen] = useState(false);
  const [error, setError] = useState('');
  const [seekAt, setSeekAt] = useState<number | null>(null);
  const [clockAt, setClockAt] = useState(() => Date.now());
  const readAt = useRef(Date.now());
  const box = useRef<HTMLDivElement>(null);

  const send = useCallback(async (extra: Record<string, unknown> = {}) => {
    try {
      const r = await source.command({ type: 'media', player: player || undefined, ...extra }, 'media', 15000);
      setStatus((r.status as MediaStatus) || null);
      readAt.current = Date.now();
      setError('');
    } catch (e) {
      if (Object.keys(extra).length) setError(e instanceof Error ? e.message : 'The player did not respond. Open it and try again.');
    }
  }, [source, player]);

  useEffect(() => {
    if (!enabled) { setStatus(null); return; }
    let stop = false;
    const tick = () => { if (!stop && document.visibilityState === 'visible') void send(); };
    tick();
    const id = window.setInterval(tick, POLL_MS);
    document.addEventListener('visibilitychange', tick);
    return () => { stop = true; window.clearInterval(id); document.removeEventListener('visibilitychange', tick); };
  }, [enabled, send]);

  // Advance the shown position between reads while playing.
  const now = status?.now ?? null;
  useEffect(() => {
    if (!open || !now?.playing) return;
    const id = window.setInterval(() => setClockAt(Date.now()), 500);
    return () => window.clearInterval(id);
  }, [open, now?.playing]);

  useEffect(() => {
    if (!open) return;
    const close = (e: Event) => {
      if (e instanceof KeyboardEvent ? e.key === 'Escape' : !box.current?.contains(e.target as Node)) setOpen(false);
    };
    window.addEventListener('pointerdown', close); window.addEventListener('keydown', close);
    return () => { window.removeEventListener('pointerdown', close); window.removeEventListener('keydown', close); };
  }, [open]);

  if (!enabled || !now) return null;
  const position = now.position == null ? null
    : Math.min(now.duration ?? Infinity, now.position + (now.playing ? Math.max(0, clockAt - readAt.current) / 1000 : 0));
  const label = `${now.title}${now.artist ? ` by ${now.artist}` : ''}`;
  const playPause = now.playing ? 'Pause' : 'Play';

  return (
    <div className="media" ref={box}>
      <button type="button" className="media-track" aria-haspopup="dialog" aria-expanded={open} aria-label={`${label}, in ${now.player_name}. Open the player.`} onClick={() => setOpen(!open)}>
        {now.art ? <img className="media-art" src={now.art} alt="" /> : <span className="media-art empty" aria-hidden="true"><Icon name="music" size={12} /></span>}
        <span className="media-text ellipsis"><span className="media-title">{now.title}</span>{now.artist && <span className="media-artist"> · {now.artist}</span>}</span>
      </button>
      <button type="button" className="status-icon-btn" aria-label="Previous track" onClick={() => send({ action: 'previous' })}><Icon name="media-previous" size={14} /></button>
      <button type="button" className="status-icon-btn" aria-label={playPause} onClick={() => send({ action: 'play_pause' })}><Icon name={now.playing ? 'media-pause' : 'media-play'} size={14} /></button>
      <button type="button" className="status-icon-btn" aria-label="Next track" onClick={() => send({ action: 'next' })}><Icon name="media-next" size={14} /></button>
      {open && (
        <div className="menu media-pane" role="dialog" aria-label="Now playing">
          {now.art ? <img className="media-pane-art" src={now.art} alt="" /> : <div className="media-pane-art empty" aria-hidden="true"><Icon name="music" size={40} /></div>}
          <div className="media-pane-title" title={now.title}>{now.title}</div>
          <div className="media-pane-sub ellipsis">{[now.artist, now.album].filter(Boolean).join(' · ') || now.player_name}</div>
          {now.duration != null && (
            <div className="media-seek">
              <span className="sub">{clock(seekAt ?? position)}</span>
              <input
                type="range" min={0} max={Math.round(now.duration)} step={1} aria-label="Position in track"
                disabled={!now.can_seek}
                value={Math.round(seekAt ?? position ?? 0)}
                onChange={(e) => setSeekAt(Number(e.target.value))}
                onPointerUp={() => { if (seekAt != null) { void send({ action: 'seek', position: seekAt }); setSeekAt(null); } }}
                onKeyUp={() => { if (seekAt != null) { void send({ action: 'seek', position: seekAt }); setSeekAt(null); } }}
              />
              <span className="sub">{clock(now.duration)}</span>
            </div>
          )}
          <div className="media-pane-controls">
            <button type="button" className="btn ghost media-btn" aria-label="Shuffle" aria-pressed={!!now.shuffle} disabled={now.shuffle == null} onClick={() => send({ action: 'shuffle', on: !now.shuffle })}><Icon name="shuffle" size={16} /></button>
            <button type="button" className="btn ghost media-btn" aria-label="Previous track" onClick={() => send({ action: 'previous' })}><Icon name="media-previous" size={18} /></button>
            <button type="button" className="btn primary media-btn media-pane-play" aria-label={playPause} onClick={() => send({ action: 'play_pause' })}><Icon name={now.playing ? 'media-pause' : 'media-play'} size={18} /></button>
            <button type="button" className="btn ghost media-btn" aria-label="Next track" onClick={() => send({ action: 'next' })}><Icon name="media-next" size={18} /></button>
            <button type="button" className="btn ghost media-btn" aria-label={`Repeat: ${now.repeat === 'track' ? 'this track' : now.repeat === 'list' ? 'all' : 'off'}`} aria-pressed={now.repeat != null && now.repeat !== 'off'} disabled={now.repeat == null} onClick={() => send({ action: 'repeat', mode: nextRepeat(now.repeat) })}>
              <Icon name="repeat" size={16} />{now.repeat === 'track' && <span className="media-repeat-one" aria-hidden="true">1</span>}
            </button>
          </div>
          {status && status.players.length > 1 && (
            <div className="media-player-pick">
              <span className="sub">Player</span>
              <Select aria-label="Player" value={player || now.player} onValueChange={setPlayer}>
                {status.players.map((p) => <SelectOption key={p.id} value={p.id}>{p.name}</SelectOption>)}
              </Select>
            </div>
          )}
          {error && <p className="media-error" role="alert">{error}</p>}
          <p className="media-note">From your computer's media controls. Turn this off in Settings, Appearance.</p>
        </div>
      )}
    </div>
  );
}
