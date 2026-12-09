// What the computer is playing, from the OS media controls, in the status bar. The daemon reads
// and controls the players; this only shows the state and sends button presses. On a phone it
// controls the desktop it is connected to.
import { useCallback, useEffect, useRef, useState, type CSSProperties, type ReactNode } from 'react';
import type { Source } from '../data/source';
import { Icon } from '../ui/Icon';
import { usePref } from '../ui/prefs';
import { Select, SelectOption } from '../ui/Select';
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

export function MediaPlayer({ source }: { source: Source }) {
  const [enabled] = usePref('media-controls', true);
  const [status, setStatus] = useState<MediaStatus | null>(null);
  const [player, setPlayer] = useState<string>('');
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

  const send = useCallback(async (extra: Record<string, unknown> = {}) => {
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
        refreshTimer.current = window.setTimeout(() => void send(), 250);
      }
      setError('');
    } catch (e) {
      if (seq !== seqRef.current) return;
      if (isAction) {
        setError(e instanceof Error ? e.message : 'The player did not respond. Open it and try again.');
        void send();
      }
    }
  }, [source, player]);

  useEffect(() => {
    if (!enabled) { setStatus(null); return; }
    let stop = false;
    const tick = () => { if (!stop && document.visibilityState === 'visible') void send(); };
    tick();
    const id = window.setInterval(tick, POLL_MS);
    document.addEventListener('visibilitychange', tick);
    return () => {
      stop = true;
      window.clearInterval(id);
      if (refreshTimer.current != null) window.clearTimeout(refreshTimer.current);
      document.removeEventListener('visibilitychange', tick);
    };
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
      {now.can_previous !== false && <button type="button" className="status-icon-btn" aria-label="Previous track" onClick={() => send({ action: 'previous' })}><Icon name="media-previous" size={14} /></button>}
      {now.can_play_pause !== false && <button type="button" className="status-icon-btn" aria-label={playPause} onClick={() => send({ action: 'play_pause' })}><Icon name={now.playing ? 'media-pause' : 'media-play'} size={14} /></button>}
      {now.can_next !== false && <button type="button" className="status-icon-btn" aria-label="Next track" onClick={() => send({ action: 'next' })}><Icon name="media-next" size={14} /></button>}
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
                  onPointerUp={() => { if (seekAt != null) { void send({ action: 'seek', position: seekAt }); setSeekAt(null); } }}
                  onKeyUp={() => { if (seekAt != null) { void send({ action: 'seek', position: seekAt }); setSeekAt(null); } }}
                />
              ) : (
                <progress className="media-progress" value={Math.round(position ?? 0)} max={Math.round(now.duration)} aria-label="Position in track" />
              )}
              <span className="sub">{clock(now.duration)}</span>
            </div>
          )}
          <div className="media-pane-controls">
            {now.shuffle != null && <button type="button" className="btn ghost media-btn" aria-label="Shuffle" aria-pressed={now.shuffle} onClick={() => send({ action: 'shuffle', on: !now.shuffle })}><Icon name="shuffle" size={16} /></button>}
            {now.can_previous !== false && <button type="button" className="btn ghost media-btn" aria-label="Previous track" onClick={() => send({ action: 'previous' })}><Icon name="media-previous" size={18} /></button>}
            {now.can_play_pause !== false && <button type="button" className="btn primary media-btn media-pane-play" aria-label={playPause} onClick={() => send({ action: 'play_pause' })}><Icon name={now.playing ? 'media-pause' : 'media-play'} size={18} /></button>}
            {now.can_next !== false && <button type="button" className="btn ghost media-btn" aria-label="Next track" onClick={() => send({ action: 'next' })}><Icon name="media-next" size={18} /></button>}
            {now.repeat != null && (
              <button type="button" className="btn ghost media-btn" aria-label={`Repeat: ${now.repeat === 'track' ? 'this track' : now.repeat === 'list' ? 'all' : 'off'}`} aria-pressed={now.repeat !== 'off'} onClick={() => send({ action: 'repeat', mode: nextRepeat(now.repeat) })}>
                <Icon name="repeat" size={16} />{now.repeat === 'track' && <span className="media-repeat-one" aria-hidden="true">1</span>}
              </button>
            )}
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
