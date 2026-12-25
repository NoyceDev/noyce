// A video or a recording: its frames in a strip, the exact frame at any time, a player, what
// changes on the picture and what is said. The desktop reads the file (crates/daemon/src/media.rs);
// this asks for the pieces and draws them. Before a file is sent only the player is there.

import { useCallback, useContext, useEffect, useRef, useState } from 'react';
import { CopyButton } from './Copy';
import type { ReadFile } from './DocumentView';
import { reason } from './format';
import { Icon } from './Icon';
import { ImageViewer } from './ImageViewer';
import { dataUrlToBlob, saveToDevice } from './save';
import { clock, frameQuote } from './send-to-agent';
import { SendToAgent } from './SendToAgent';
import { LoadError, SkRows } from './Skeleton';

/** How the frames lie on the sheets (crates/core/src/media/sheet.rs). */
interface Plan { from: number; every: number; frames: number; columns: number; rows: number; width: number; height: number; label: number }
interface Found {
  reading: { step: string; percent: number } | null;
  failed: string | null;
  stopped: boolean;
  media: {
    info: { duration: number; picture: { width: number; height: number; rate: number } | null; sound: string | null } | null;
    plan: Plan | null;
    cues: { from: number; to: number; text: string }[];
    notes: string[];
    missing: { text: string; commands: string[] }[];
  } | null;
  changes: { at: number; said: string }[];
  words: string | null;
  sheets: number;
  size: number;
  plays: boolean;
}

const TYPES: Record<string, string> = { mp4: 'video/mp4', mov: 'video/mp4', webm: 'video/webm', mkv: 'video/x-matroska', avi: 'video/x-msvideo', mp3: 'audio/mpeg', wav: 'audio/wav', m4a: 'audio/mp4', ogg: 'audio/ogg', flac: 'audio/flac' };
const STRIP = 72;

/** The frames of one sheet as buttons. The sheet is fetched when it comes into view. */
function Frames({ n, plan, at, read, onPick }: { n: number; plan: Plan; at: number; read: ReadFile; onPick: (ms: number) => void }) {
  const place = useRef<HTMLDivElement>(null);
  const [sheet, setSheet] = useState('');
  useEffect(() => {
    let live = true;
    const observer = new IntersectionObserver(([it]) => {
      if (!it.isIntersecting) return;
      observer.disconnect();
      read({ sheet: n }).then((reply) => { if (live) setSheet(String(reply.picture)); }).catch(() => undefined);
    }, { rootMargin: '0px 400px' });
    if (place.current) observer.observe(place.current);
    return () => { live = false; observer.disconnect(); };
  }, [n, read]);
  const on = plan.columns * plan.rows;
  const scale = STRIP / plan.height;
  return (
    <div ref={place} className="media-frames">
      {Array.from({ length: Math.min(on, plan.frames - n * on) }, (_, i) => {
        const time = plan.from + (n * on + i) * plan.every;
        const [x, y] = [(i % plan.columns) * plan.width, Math.floor(i / plan.columns) * (plan.height + plan.label) + plan.label];
        return (
          <button key={i} type="button" data-at={time} aria-label={`Frame at ${clock(time)}`} aria-pressed={at >= time && at < time + plan.every} onClick={() => onPick(time)}>
            <span style={{ width: plan.width * scale, height: STRIP, backgroundImage: sheet && `url("${sheet}")`, backgroundSize: `${plan.columns * plan.width * scale}px auto`, backgroundPosition: `${-x * scale}px ${-y * scale}px` }} />
            {clock(time)}
          </button>
        );
      })}
    </div>
  );
}

export function MediaView({ file, read }: { file: { path: string; name: string; kind: string; dataUrl?: string }; read?: ReadFile }) {
  const { path, name, kind } = file;
  const video = kind === 'video';
  const to = useContext(SendToAgent);
  const [found, setFound] = useState<Found | null>(null);
  const [failed, setFailed] = useState('');
  const [turn, setTurn] = useState(0);
  const [at, setAt] = useState(0);
  const [frame, setFrame] = useState<{ src: string; at: number } | null>(null);
  const [frameFailed, setFrameFailed] = useState('');
  const [url, setUrl] = useState('');
  /** How much of the file is here to be played, in percent; null when nobody asked. */
  const [loading, setLoading] = useState<number | null>(null);
  const [playing, setPlaying] = useState(!read);
  const [note, setNote] = useState('');
  const player = useRef<HTMLVideoElement>(null);
  const strip = useRef<HTMLDivElement>(null);
  const view = useRef<HTMLDivElement>(null);
  const live = useRef(true);
  useEffect(() => { live.current = true; return () => { live.current = false; }; }, []);

  // Asks until all of it is read.
  const again = useRef(false);
  useEffect(() => {
    if (!read) return undefined;
    let on = true;
    let wait = 0;
    const look = () => {
      const ask = again.current ? { again: true } : {};
      again.current = false;
      read(ask).then((reply) => {
        if (!on) return;
        setFailed('');
        setFound(reply as unknown as Found);
        if (reply.reading) wait = window.setTimeout(look, 700);
      }).catch((error: unknown) => { if (on) setFailed(reason(error, 'The desktop did not answer.')); });
    };
    look();
    return () => { on = false; clearTimeout(wait); };
  }, [read, turn]);
  const retry = () => { again.current = true; setFound(null); setFrame(null); setTurn((it) => it + 1); };
  const stop = () => { read?.({ stop: true }).then((reply) => setFound(reply as unknown as Found)).catch((error: unknown) => setNote(reason(error, 'It could not be stopped.'))); };

  // The exact frame at a time. The last one asked for counts.
  const seen = Boolean(found?.media?.info?.picture) && !playing;
  useEffect(() => {
    if (!read || !seen) return undefined;
    let on = true;
    const wait = setTimeout(() => {
      read({ frame: at }).then((reply) => { if (on) { setFrameFailed(''); setFrame({ src: String(reply.picture), at: Number(reply.at) }); } })
        .catch((error: unknown) => { if (on) setFrameFailed(reason(error, 'The desktop did not answer.')); });
    }, 60);
    return () => { on = false; clearTimeout(wait); };
  }, [at, read, seen]);
  useEffect(() => {
    // Only the strip scrolls: scrollIntoView would move the panes around it too.
    const [box, one] = [strip.current, strip.current?.querySelector('[aria-pressed="true"]')?.getBoundingClientRect()];
    if (!box || !one) return;
    const { left, right } = box.getBoundingClientRect();
    if (one.left < left) box.scrollLeft += one.left - left - 12;
    else if (one.right > right) box.scrollLeft += one.right - right + 12;
  }, [at]);

  // A file that is not sent yet is here already.
  useEffect(() => {
    const blob = file.dataUrl ? dataUrlToBlob(file.dataUrl) : null;
    if (blob) setUrl(URL.createObjectURL(blob));
  }, [file.dataUrl]);
  useEffect(() => () => { if (url) URL.revokeObjectURL(url); }, [url]);

  const play = async () => {
    setPlaying(true);
    setNote('');
    if (url || loading != null || !read || !found) return;
    setLoading(0);
    try {
      const parts: Blob[] = [];
      for (let have = 0; have < found.size;) {
        const part = dataUrlToBlob(`data:;base64,${String((await read({ from: have })).data)}`);
        if (!live.current) return;
        if (!part?.size) throw new Error('The file changed while it was read. Open it again.');
        parts.push(part);
        have += part.size;
        setLoading(Math.floor((have / found.size) * 100));
      }
      setUrl(URL.createObjectURL(new Blob(parts, { type: TYPES[name.split('.').pop()!.toLowerCase()] })));
    } catch (error) {
      if (live.current) { setPlaying(false); setNote(reason(error, 'It could not be loaded.')); }
    }
    if (live.current) setLoading(null);
  };
  const show = useCallback((ms: number) => {
    setAt(Math.max(0, ms));
    if (player.current) { player.current.currentTime = ms / 1000; if (video) player.current.pause(); }
    if (video) setPlaying(false);
    // In a low pane the frame may be scrolled away.
    view.current?.scrollTo({ top: 0 });
  }, [video]);

  const media = found?.media;
  const plan = media?.plan;
  const put = to && (to.blocked ? to.side : to.add);
  const send = () => {
    const blob = frame && dataUrlToBlob(frame.src);
    if (!blob || !put) return;
    const own = `${name.replace(/^[0-9a-f]{12}-/, '').replace(/\.[^.]+$/, '')}-frame-${frame.at}.jpg`;
    put(frameQuote(path, frame.at, own), [new File([blob], own, { type: 'image/jpeg' })]);
  };
  const save = async (what: 'sheets' | 'text') => {
    try {
      if (what === 'text') await saveToDevice(`${name}.md`, { text: String((await read!({ text: true })).text) });
      else for (let n = 0; n < found!.sheets; n += 1) await saveToDevice(`${name}.sheet-${n + 1}.jpg`, { dataUrl: String((await read!({ sheet: n })).picture) });
      setNote('');
    } catch (error) { setNote(`Could not save it. ${reason(error, 'The desktop did not answer.')}`); }
  };

  const element = url && (
    <video ref={player} className={video ? undefined : 'media-sound'} src={url} controls autoPlay={Boolean(read)} playsInline aria-label={name}
      onLoadedMetadata={(event) => { if (at) event.currentTarget.currentTime = at / 1000; }}
      onError={() => { setUrl(''); setPlaying(false); setNote(`This browser cannot play this kind of file.${read ? ' What Noyce read in it is below.' : ' Noyce shows what is in it once you send it.'}`); }} />
  );
  const time = (ms: number) => <button type="button" className="link-btn media-time" onClick={() => show(ms)} title={video ? `Show the frame at ${clock(ms)}` : `Go to ${clock(ms)}`}>{clock(ms)}</button>;

  if (!read) return <div className="doc-view"><div className="media-stage" data-kind={kind}>{element || <p className="faint">{note || 'Loading...'}</p>}</div></div>;
  if (!found) {
    return <div className="doc-view">{failed
      ? <div className="ov-empty"><LoadError what={name} reason={failed} recovery="Choose Retry, or open the file in another app." onRetry={retry} compact /></div>
      : <div className="doc-page" role="status" aria-label={`Reading ${name}`}><SkRows n={8} icon={false} /></div>}</div>;
  }
  const canPlay = Boolean(media?.info) && found.plays;
  return (
    <div ref={view} className="doc-view media-view" data-reading={Boolean(found.reading)}>
      {found.reading && <div className="media-progress" role="status">
        <span className="grow">{found.reading.step}{found.reading.percent > 0 && `, ${found.reading.percent}%`}</span>
        <progress max={100} value={found.reading.percent || undefined} aria-label={found.reading.step} />
        <button type="button" className="btn sm" onClick={stop}>Stop</button>
      </div>}
      {media?.info && <div className="doc-bar">
        {canPlay && (playing && video
          ? <button type="button" className="btn outline" disabled={!url} title="Stop the video here and show this frame at full size" onClick={() => show(Math.round((player.current?.currentTime ?? 0) * 1000))}>Show this frame</button>
          : (video || !url) && <button type="button" className="btn outline" disabled={loading != null} onClick={() => void play()}>{loading != null ? `Loading, ${loading}%` : 'Play'}</button>)}
        {video && !playing && frame && put && <button type="button" className="btn primary" onClick={send} title={to?.blocked ? 'Ask about this frame in a side chat' : 'Attach this frame to your message'}><Icon name={to?.blocked ? 'chats' : 'attach'} size={15} />{to?.blocked ? 'Ask in side chat' : 'Add frame to message'}</button>}
        <span className="grow" />
        {found.sheets > 0 && <button type="button" className="btn ghost" title="Save the sheets of frames with their times, for example to attach them to an issue" onClick={() => void save('sheets')}>Save frames</button>}
        <button type="button" className="btn ghost" title="Save what changes and what is said as text, for example to attach it to an issue" onClick={() => void save('text')}>Save text</button>
      </div>}
      {note && <p className="term-note" role="status">{note}</p>}
      {media?.info?.picture && <div className="media-stage" data-kind="video">
        {playing ? element || <p className="faint" role="status">Loading the video, {loading ?? 0}%</p>
          : frameFailed ? <div className="ov-empty"><LoadError what="this frame" reason={frameFailed} recovery="Choose another time." onRetry={() => { setFrameFailed(''); setTurn((it) => it + 1); }} compact /></div>
          : frame ? <ImageViewer src={frame.src} alt={`${name}, frame at ${clock(frame.at)}`} path={path} place={`the frame at ${clock(frame.at)}`} position={clock(frame.at)}
            onPrev={plan ? () => show(Math.max(0, at - plan.every)) : undefined} onNext={plan ? () => show(Math.min(plan.from + (plan.frames - 1) * plan.every, at + plan.every)) : undefined} />
          : <SkRows n={3} icon={false} />}
      </div>}
      {!video && element}
      {plan && found.sheets > 0 && <div ref={strip} className="media-strip" role="group" aria-label={`Frames, one every ${plan.every / 1000} seconds`}>
        {Array.from({ length: found.sheets }, (_, n) => <Frames key={n} n={n} plan={plan} at={at} read={read} onPick={show} />)}
      </div>}
      <div className="doc-page media-page" role="region" aria-label={`What is in ${name}`} tabIndex={0}>
        {found.failed && <LoadError what={name} reason={found.failed} recovery="Choose Retry to read it again." onRetry={retry} compact />}
        {!media && !found.failed && <p className="faint">Noyce reads the frames first. They show here in a moment.</p>}
        {media?.missing.map((it) => (
          <div key={it.text} className="doc-note" role="note">
            <p>{it.text}</p>
            {it.commands.map((command) => <p key={command} className="media-command"><code>{command}</code><CopyButton text={command} label="Copy command" /></p>)}
            <button type="button" className="btn sm" onClick={retry}>Try again</button>
          </div>
        ))}
        {!found.failed && media?.notes.map((it) => <p key={it} className="doc-note" role="note">{it}</p>)}
        {!found.failed && found.stopped && <p><button type="button" className="btn sm" onClick={retry}>Read it again</button></p>}
        {media?.info && <p className="faint">{[`${clock(media.info.duration)} long`, media.info.picture && `${media.info.picture.width} x ${media.info.picture.height}`, media.info.picture && `about ${Math.round(media.info.picture.rate)} frames a second`, !media.info.sound && 'no sound'].filter(Boolean).join(', ')}{!found.plays && '. It is too large to play here; open it in another app to play it'}</p>}
        {media?.cues.length ? <section>
          <div className="doc-heading" role="heading" aria-level={3}>Transcript</div>
          <p className="faint">{found.words}</p>
          {media.cues.map((it, i) => <p key={i} className="media-line" data-place={`at ${clock(it.from)}`}>{time(it.from)}<span>{it.text}</span></p>)}
        </section> : null}
        {video && media?.info?.picture && <section>
          <div className="doc-heading" role="heading" aria-level={3}>What changes on the picture</div>
          {found.changes.length ? found.changes.map((it, i) => <p key={i} className="media-line" data-place={`at ${clock(it.at)}`}>{time(it.at)}<span>{it.said}</span></p>) : <p className="faint">Nothing that Noyce noticed.</p>}
        </section>}
      </div>
    </div>
  );
}
