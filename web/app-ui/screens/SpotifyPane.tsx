import { useEffect, useState, type CSSProperties, type ReactNode } from 'react';
import type { Source } from '../data/source';
import { Icon } from '../ui/Icon';
import { EmptyState } from '../ui/Primitives';
import { LoadError, LoadingState, SkRows } from '../ui/Skeleton';
import { SpotifyArt } from '../ui/SpotifyArt';
import { SpotifyNowPlaying } from '../ui/SpotifyNowPlaying';
import { formatDurationMs, type SpotifyPlaylist, type SpotifySearchResults, type SpotifyTrack } from '../ui/spotify';
import { useSpotify } from '../ui/useSpotify';
import { Segmented } from './Settings';

type View = 'library' | 'queue';

function Row({ source, art, title, sub, meta, onPlay, onQueue }: { source: Source; art?: string | null; title: string; sub?: string | null; meta?: string; onPlay: () => void; onQueue?: () => void }) {
  return (
    <div className="sp-row">
      <button type="button" className="sp-row-main" onClick={onPlay} title={`Play ${title}`}>
        {art ? <SpotifyArt source={source} url={art} className="sp-row-art" /> : <span className="sp-row-art" aria-hidden="true" />}
        <span className="sp-row-text">
          <span className="ellipsis">{title}</span>
          {sub && <span className="sub ellipsis">{sub}</span>}
        </span>
        {meta && <span className="sub sp-row-meta">{meta}</span>}
      </button>
      {onQueue && <button type="button" className="icon-btn" aria-label={`Add ${title} to queue`} onClick={onQueue}><Icon name="queue" size={14} /></button>}
    </div>
  );
}

export function SpotifyPane({
  source,
  position,
  layoutControl,
  onClose,
  onOpenSettings,
}: {
  source: Source;
  position?: CSSProperties;
  layoutControl?: ReactNode;
  onClose: () => void;
  onOpenSettings?: () => void;
}) {
  const spotify = useSpotify(source, { pollMs: 4000 });
  const { connected, error, cmd, act } = spotify;
  const [view, setView] = useState<View>('library');
  const [queue, setQueue] = useState<SpotifyTrack[] | null>(null);
  const [playlists, setPlaylists] = useState<SpotifyPlaylist[]>([]);
  const [recent, setRecent] = useState<SpotifyTrack[] | null>(null);
  const [openList, setOpenList] = useState<SpotifyPlaylist | null>(null);
  const [listTracks, setListTracks] = useState<SpotifyTrack[] | null>(null);
  // What could not be read, so it is not shown as an empty list; another try reads it again.
  const [failed, setFailed] = useState<'' | 'queue' | 'library' | 'playlist'>('');
  const [attempt, setAttempt] = useState(0);
  const [query, setQuery] = useState('');
  const [results, setResults] = useState<SpotifySearchResults | null>(null);

  // Up next changes with the track; the library does not.
  const queueKey = view === 'queue' ? spotify.playback?.track?.uri : undefined;
  useEffect(() => {
    if (!connected) return;
    let live = true;
    setFailed('');
    if (view === 'queue') {
      void cmd({ action: 'queue' }).then((r) => {
        if (!live) return;
        if (r && Array.isArray(r.queue)) setQueue(r.queue as SpotifyTrack[]); else setFailed('queue');
      });
    } else {
      void Promise.all([cmd({ action: 'playlists' }), cmd({ action: 'recent' })]).then(([lists, songs]) => {
        if (!live) return;
        if (lists && Array.isArray(lists.playlists)) setPlaylists(lists.playlists as SpotifyPlaylist[]);
        if (songs && Array.isArray(songs.tracks)) setRecent(songs.tracks as SpotifyTrack[]);
        if (!Array.isArray(lists?.playlists) || !Array.isArray(songs?.tracks)) setFailed('library');
      });
    }
    return () => { live = false; };
  }, [connected, view, cmd, queueKey, attempt]);

  const search = async (q: string) => {
    if (!q.trim()) { setResults(null); return; }
    const r = await cmd({ action: 'search', query: q.trim() });
    if (r?.results) setResults(r.results as SpotifySearchResults);
  };
  const openPlaylist = async (pl: SpotifyPlaylist) => {
    setOpenList(pl);
    setListTracks(null);
    setFailed('');
    const r = await cmd({ action: 'playlist_items', playlist_id: pl.id });
    if (r && Array.isArray(r.tracks)) setListTracks(r.tracks as SpotifyTrack[]); else setFailed('playlist');
  };
  const play = (payload: Record<string, unknown>) => void act('play', payload);
  const enqueue = (uri: string) => void cmd({ action: 'queue_add', uri });

  return (
    <section className="panel wk-pane sp-pane" data-pane="spotify" style={position} aria-label="Spotify">
      <header className="diff-head">
        {layoutControl}
        <span className="grow ellipsis"><b>Spotify</b></span>
        <button type="button" className="icon-btn" aria-label="Refresh Spotify" onClick={() => { void spotify.refresh(); void spotify.refreshDevices(); }}><Icon name="refresh" size={16} /></button>
        <button type="button" className="icon-btn" aria-label="Close Spotify pane" onClick={onClose}><Icon name="close" size={16} /></button>
      </header>

      {connected === null ? (
        <div className="sp-body"><LoadingState loading error={error} what="Spotify" onRetry={() => void spotify.refresh()} skeleton={<SkRows n={6} />} /></div>
      ) : connected === false ? (
        <EmptyState size="fill" icon={<Icon name="music" size={28} />} title="Connect Spotify" reason="Sign in once with your Spotify account to play music here while your agents work."
          action={onOpenSettings && <button type="button" className="btn primary" onClick={onOpenSettings}>Connect Spotify</button>} />
      ) : (
        <div className="sp-body">
          <SpotifyNowPlaying source={source} spotify={spotify} />
          {error && <p className="media-error" role="alert">{error}</p>}

          <form className="sp-search" role="search" onSubmit={(e) => { e.preventDefault(); void search(query); }}>
            <Icon name="search" size={14} />
            <input type="search" aria-label="Search Spotify" placeholder="Search songs and playlists" value={query}
              onChange={(e) => { setQuery(e.target.value); if (!e.target.value) setResults(null); }} />
          </form>

          {results ? (
            <div className="sp-list">
              <div className="sp-list-head"><span>Results</span><button type="button" className="icon-btn" aria-label="Clear results" title="Clear" onClick={() => { setQuery(''); setResults(null); }}><Icon name="close" size={14} /></button></div>
              {results.tracks.map((t) => <Row key={t.uri} source={source} art={t.art_url} title={t.name} sub={t.artist} meta={formatDurationMs(t.duration_ms)} onPlay={() => play({ uri: t.uri })} onQueue={() => enqueue(t.uri)} />)}
              {results.playlists.map((pl) => <Row key={pl.uri} source={source} art={pl.art_url} title={pl.name} sub={`Playlist${pl.owner ? ` by ${pl.owner}` : ''}`} onPlay={() => play({ context_uri: pl.uri })} />)}
              {results.tracks.length + results.playlists.length === 0 && <EmptyState size="inline" title="No songs or playlists match." />}
            </div>
          ) : openList ? (
            <div className="sp-list">
              <div className="sp-list-head">
                <button type="button" className="btn ghost sp-link" onClick={() => setOpenList(null)} title={openList.name}><Icon name="back" size={14} /> <span className="ellipsis">{openList.name}</span></button>
                <button type="button" className="btn primary sp-link" onClick={() => play({ context_uri: openList.uri })}><Icon name="media-play" size={12} /> Play</button>
              </div>
              {failed === 'playlist' ? <LoadError what="this playlist" onRetry={() => void openPlaylist(openList)} compact /> : listTracks === null ? <SkRows n={4} /> : listTracks.length === 0 && <EmptyState size="inline" title="This playlist has no songs." />}
              {listTracks?.map((t, i) => <Row key={`${t.uri}-${i}`} source={source} art={t.art_url} title={t.name} sub={t.artist} meta={formatDurationMs(t.duration_ms)} onPlay={() => play({ uri: t.uri })} onQueue={() => enqueue(t.uri)} />)}
            </div>
          ) : (
            <>
              <div className="sp-views"><Segmented label="Spotify views" value={view} options={[['library', 'Library'], ['queue', 'Up next']]} onChange={setView} /></div>
              {view === 'queue' ? (
                <div className="sp-list">
                  {failed === 'queue' && <LoadError what="what is up next" onRetry={() => setAttempt((n) => n + 1)} compact />}
                  {queue === null ? !failed && <SkRows n={4} /> : queue.length === 0 ? !failed && <EmptyState size="inline" title="Nothing is up next." reason="Add songs from your library or a search." /> : queue.map((t, i) => <Row key={`${t.uri}-${i}`} source={source} art={t.art_url} title={t.name} sub={t.artist} meta={formatDurationMs(t.duration_ms)} onPlay={() => play({ uri: t.uri })} />)}
                </div>
              ) : (
                <div className="sp-list">
                  {failed === 'library' && <LoadError what="all of your library" onRetry={() => setAttempt((n) => n + 1)} compact />}
                  {!failed && recent === null && <SkRows n={4} />}
                  {!failed && recent?.length === 0 && playlists.length === 0 && <EmptyState size="inline" title="Your library is empty." reason="Playlists you save and songs you play in Spotify show here." />}
                  {playlists.length > 0 && <div className="sp-list-head"><span>Playlists</span></div>}
                  {playlists.map((pl) => <Row key={pl.id} source={source} art={pl.art_url} title={pl.name} sub={pl.owner} meta={pl.track_count != null ? `${pl.track_count}` : undefined} onPlay={() => void openPlaylist(pl)} />)}
                  {recent && recent.length > 0 && <div className="sp-list-head"><span>Recently played</span></div>}
                  {recent?.map((t, i) => <Row key={`${t.uri}-${i}`} source={source} art={t.art_url} title={t.name} sub={t.artist} onPlay={() => play({ uri: t.uri })} onQueue={() => enqueue(t.uri)} />)}
                </div>
              )}
            </>
          )}
        </div>
      )}
    </section>
  );
}
