import { useCallback, useEffect, useState, type CSSProperties, type ReactNode } from 'react';
import type { Source } from '../data/source';
import { Icon } from '../ui/Icon';
import { SpotifyArt } from '../ui/SpotifyArt';
import {
  desktopSpotifyBridge,
  formatDurationMs,
  type SpotifyDevice,
  type SpotifyPlaybackState,
  type SpotifyPlaylist,
  type SpotifySearchResults,
  type SpotifyTrack,
} from '../ui/spotify';

type PaneTab = 'now' | 'queue' | 'library';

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
  const [tab, setTab] = useState<PaneTab>('now');
  const [connected, setConnected] = useState<boolean | null>(null);
  const [playback, setPlayback] = useState<SpotifyPlaybackState | null>(null);
  const [devices, setDevices] = useState<SpotifyDevice[]>([]);
  const [queue, setQueue] = useState<SpotifyTrack[]>([]);
  const [playlists, setPlaylists] = useState<SpotifyPlaylist[]>([]);
  const [selectedPlaylist, setSelectedPlaylist] = useState<SpotifyPlaylist | null>(null);
  const [playlistTracks, setPlaylistTracks] = useState<SpotifyTrack[]>([]);
  const [recent, setRecent] = useState<SpotifyTrack[]>([]);
  const [searchQuery, setSearchQuery] = useState('');
  const [searchResults, setSearchResults] = useState<SpotifySearchResults | null>(null);
  const [liked, setLiked] = useState<boolean | null>(null);
  const [error, setError] = useState('');

  const cmd = useCallback(async (payload: Record<string, unknown>) => {
    setError('');
    try {
      return await source.command({ type: 'spotify', ...payload }, 'spotify', 15000);
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Spotify request failed.');
      return null;
    }
  }, [source]);

  const refreshStatus = useCallback(async () => {
    const r = await cmd({ action: 'status' });
    if (!r) return;
    setConnected(Boolean(r.connected));
    setPlayback((r.playback as SpotifyPlaybackState | null) ?? null);
  }, [cmd]);

  const refreshDevices = useCallback(async () => {
    const r = await cmd({ action: 'devices' });
    if (r && Array.isArray(r.devices)) setDevices(r.devices as SpotifyDevice[]);
  }, [cmd]);

  useEffect(() => {
    void refreshStatus();
    void refreshDevices();
    const id = window.setInterval(() => {
      if (document.visibilityState === 'visible') void refreshStatus();
    }, 4000);
    return () => window.clearInterval(id);
  }, [refreshStatus, refreshDevices]);

  const trackUri = playback?.track?.uri;
  useEffect(() => {
    if (!connected || !trackUri) { setLiked(null); return; }
    void cmd({ action: 'like_check', uri: trackUri }).then((r) => {
      if (r && typeof r.saved === 'boolean') setLiked(r.saved);
    });
  }, [connected, trackUri, cmd]);

  useEffect(() => {
    if (!connected) return;
    if (tab === 'queue') {
      void cmd({ action: 'queue' }).then((r) => {
        if (r && Array.isArray(r.queue)) setQueue(r.queue as SpotifyTrack[]);
      });
    } else if (tab === 'library') {
      void cmd({ action: 'playlists' }).then((r) => {
        if (r && Array.isArray(r.playlists)) setPlaylists(r.playlists as SpotifyPlaylist[]);
      });
      void cmd({ action: 'recent' }).then((r) => {
        if (r && Array.isArray(r.tracks)) setRecent(r.tracks as SpotifyTrack[]);
      });
    }
  }, [connected, tab, cmd]);

  const runSearch = async () => {
    const q = searchQuery.trim();
    if (!q) { setSearchResults(null); return; }
    const r = await cmd({ action: 'search', query: q });
    if (r && r.results) setSearchResults(r.results as SpotifySearchResults);
  };

  const openPlaylist = async (pl: SpotifyPlaylist) => {
    setSelectedPlaylist(pl);
    const r = await cmd({ action: 'playlist_items', playlist_id: pl.id });
    if (r && Array.isArray(r.tracks)) setPlaylistTracks(r.tracks as SpotifyTrack[]);
  };

  const playUri = async (payload: Record<string, unknown>) => {
    await cmd({ action: 'play', ...payload });
    window.setTimeout(() => void refreshStatus(), 250);
  };

  return (
    <aside className="tool-pane spotify-pane" style={position} aria-label="Spotify">
      <header className="tool-pane-head">
        {layoutControl}
        <Icon name="music" size={15} />
        <span className="tool-pane-title">Spotify</span>
        <div className="tool-pane-actions" style={{ marginLeft: 'auto', display: 'flex', gap: 4 }}>
          <button type="button" className="icon-btn" aria-label="Refresh Spotify" onClick={() => { void refreshStatus(); void refreshDevices(); }}>
            <Icon name="refresh" size={14} />
          </button>
          <button type="button" className="icon-btn" aria-label="Close Spotify pane" onClick={onClose}>
            <Icon name="close" size={14} />
          </button>
        </div>
      </header>

      {connected === false ? (
        <div className="spotify-pane-empty" style={{ padding: 16, display: 'flex', flexDirection: 'column', gap: 10 }}>
          <p className="sub">Connect your Spotify Developer Client ID in Settings to control playback, browse playlists, and switch Connect devices.</p>
          <div style={{ display: 'flex', gap: 8 }}>
            {onOpenSettings && <button type="button" className="btn primary" onClick={onOpenSettings}>Open Spotify settings</button>}
            {desktopSpotifyBridge()?.openSpotify && (
              <button type="button" className="btn" onClick={() => void desktopSpotifyBridge()?.openSpotify?.('spotify:')}>Open Spotify app</button>
            )}
          </div>
        </div>
      ) : (
        <>
          <div role="tablist" aria-label="Spotify views" className="spotify-tabs" style={{ display: 'flex', gap: 4, padding: '6px 12px', borderBottom: '1px solid var(--line)' }}>
            {(['now', 'queue', 'library'] as const).map((t) => (
              <button
                key={t}
                type="button"
                role="tab"
                aria-selected={tab === t}
                className={`btn ${tab === t ? 'primary' : 'ghost'}`}
                style={{ fontSize: 12, padding: '4px 10px' }}
                onClick={() => setTab(t)}
              >
                {t === 'now' ? 'Now Playing' : t === 'queue' ? 'Queue' : 'Library'}
              </button>
            ))}
          </div>

          <div className="spotify-pane-body" style={{ flex: 1, overflowY: 'auto', padding: 12, display: 'flex', flexDirection: 'column', gap: 12 }}>
            {error && <p className="media-error" role="alert">{error}</p>}

            {tab === 'now' && (
              <>
                {playback?.track ? (
                  <div style={{ display: 'flex', flexDirection: 'column', gap: 10 }}>
                    <div style={{ display: 'flex', gap: 12, alignItems: 'center' }}>
                      <SpotifyArt source={source} url={playback.track.art_url} className="spotify-pane-art" />
                      <div style={{ minWidth: 0, flex: 1 }}>
                        <div className="ellipsis" style={{ fontWeight: 600 }}>{playback.track.name}</div>
                        <div className="sub ellipsis">{playback.track.artist}</div>
                        {playback.track.album && <div className="sub ellipsis">{playback.track.album}</div>}
                      </div>
                      {liked != null && (
                        <button
                          type="button"
                          className="icon-btn"
                          aria-label={liked ? 'Remove from Liked Songs' : 'Save to Liked Songs'}
                          aria-pressed={liked}
                          onClick={() => void cmd({ action: 'like_set', uri: playback.track!.uri, saved: !liked }).then((r) => {
                            if (r && typeof r.saved === 'boolean') setLiked(r.saved);
                          })}
                        >
                          <Icon name="heart" size={16} />
                        </button>
                      )}
                    </div>

                    <div className="media-pane-controls">
                      <button type="button" className="btn ghost media-btn" aria-label="Shuffle" aria-pressed={playback.shuffle_state} onClick={() => void cmd({ action: 'shuffle', on: !playback.shuffle_state }).then(() => refreshStatus())}>
                        <Icon name="shuffle" size={16} />
                      </button>
                      <button type="button" className="btn ghost media-btn" aria-label="Previous track" onClick={() => void cmd({ action: 'previous' }).then(() => refreshStatus())}>
                        <Icon name="media-previous" size={18} />
                      </button>
                      <button type="button" className="btn primary media-btn media-pane-play" aria-label={playback.is_playing ? 'Pause' : 'Play'} onClick={() => void cmd({ action: playback.is_playing ? 'pause' : 'play' }).then(() => refreshStatus())}>
                        <Icon name={playback.is_playing ? 'media-pause' : 'media-play'} size={18} />
                      </button>
                      <button type="button" className="btn ghost media-btn" aria-label="Next track" onClick={() => void cmd({ action: 'next' }).then(() => refreshStatus())}>
                        <Icon name="media-next" size={18} />
                      </button>
                      <button type="button" className="btn ghost media-btn" aria-label={`Repeat: ${playback.repeat_state}`} aria-pressed={playback.repeat_state !== 'off'} onClick={() => {
                        const next = playback.repeat_state === 'off' ? 'context' : playback.repeat_state === 'context' ? 'track' : 'off';
                        void cmd({ action: 'repeat', mode: next }).then(() => refreshStatus());
                      }}>
                        <Icon name="repeat" size={16} />
                      </button>
                    </div>

                    {playback.device?.supports_volume && playback.device.volume_percent != null && (
                      <label style={{ display: 'flex', alignItems: 'center', gap: 8 }}>
                        <Icon name="volume" size={14} />
                        <input
                          type="range"
                          min={0}
                          max={100}
                          aria-label="Volume"
                          defaultValue={playback.device.volume_percent}
                          onPointerUp={(e) => void cmd({ action: 'volume', volume_percent: Number((e.target as HTMLInputElement).value) })}
                          onKeyUp={(e) => void cmd({ action: 'volume', volume_percent: Number((e.target as HTMLInputElement).value) })}
                          style={{ flex: 1 }}
                        />
                      </label>
                    )}
                  </div>
                ) : (
                  <div style={{ display: 'flex', flexDirection: 'column', gap: 8 }}>
                    <p className="sub">No active Spotify Connect playback.</p>
                    {desktopSpotifyBridge()?.openSpotify && (
                      <button type="button" className="btn" onClick={() => void desktopSpotifyBridge()?.openSpotify?.('spotify:')}>
                        Open Spotify app
                      </button>
                    )}
                  </div>
                )}

                <div style={{ borderTop: '1px solid var(--line)', paddingTop: 10 }}>
                  <div className="sub" style={{ marginBottom: 6 }}>Connect devices</div>
                  {devices.length === 0 ? (
                    <p className="sub">No active devices found. Open Spotify on a device to transfer playback.</p>
                  ) : (
                    <div style={{ display: 'flex', flexDirection: 'column', gap: 4 }}>
                      {devices.map((d) => (
                        <button
                          key={d.id || d.name}
                          type="button"
                          className={`btn ${d.is_active ? 'primary' : 'ghost'}`}
                          style={{ justifyContent: 'space-between', textAlign: 'left' }}
                          disabled={!d.id || d.is_restricted}
                          onClick={() => d.id && void cmd({ action: 'transfer', device_id: d.id, play: true }).then(() => { void refreshStatus(); void refreshDevices(); })}
                        >
                          <span className="ellipsis"><Icon name="speaker" size={14} /> {d.name}</span>
                          <span className="sub">{d.is_active ? 'Active' : d.type}</span>
                        </button>
                      ))}
                    </div>
                  )}
                </div>
              </>
            )}

            {tab === 'queue' && (
              <div style={{ display: 'flex', flexDirection: 'column', gap: 6 }}>
                {queue.length === 0 ? (
                  <p className="sub">Queue is empty.</p>
                ) : (
                  queue.map((t, i) => (
                    <button
                      key={`${t.uri}-${i}`}
                      type="button"
                      className="btn ghost"
                      style={{ justifyContent: 'space-between', textAlign: 'left' }}
                      onClick={() => void playUri({ uri: t.uri })}
                    >
                      <span className="ellipsis">{t.name} · <span className="sub">{t.artist}</span></span>
                      <span className="sub">{formatDurationMs(t.duration_ms)}</span>
                    </button>
                  ))
                )}
              </div>
            )}

            {tab === 'library' && (
              <div style={{ display: 'flex', flexDirection: 'column', gap: 10 }}>
                <form onSubmit={(e) => { e.preventDefault(); void runSearch(); }} style={{ display: 'flex', gap: 6 }}>
                  <input
                    type="search"
                    className="input"
                    aria-label="Search Spotify"
                    placeholder="Search tracks, albums, playlists..."
                    value={searchQuery}
                    onChange={(e) => setSearchQuery(e.target.value)}
                    style={{ flex: 1 }}
                  />
                  <button type="submit" className="btn">Search</button>
                </form>

                {searchResults && (
                  <div style={{ display: 'flex', flexDirection: 'column', gap: 4 }}>
                    <div className="sub">Search results</div>
                    {searchResults.tracks.map((t) => (
                      <div key={t.uri} style={{ display: 'flex', gap: 4, alignItems: 'center' }}>
                        <button type="button" className="btn ghost" style={{ flex: 1, justifyContent: 'flex-start', textAlign: 'left' }} onClick={() => void playUri({ uri: t.uri })}>
                          <span className="ellipsis">{t.name} · <span className="sub">{t.artist}</span></span>
                        </button>
                        <button type="button" className="icon-btn" aria-label={`Queue ${t.name}`} onClick={() => void cmd({ action: 'queue_add', uri: t.uri })}>
                          <Icon name="queue" size={14} />
                        </button>
                      </div>
                    ))}
                    {searchResults.playlists.map((pl) => (
                      <button key={pl.uri} type="button" className="btn ghost" style={{ justifyContent: 'flex-start', textAlign: 'left' }} onClick={() => void playUri({ context_uri: pl.uri })}>
                        <span className="ellipsis">Playlist: {pl.name}</span>
                      </button>
                    ))}
                  </div>
                )}

                {selectedPlaylist ? (
                  <div style={{ display: 'flex', flexDirection: 'column', gap: 4 }}>
                    <div style={{ display: 'flex', alignItems: 'center', gap: 8 }}>
                      <button type="button" className="btn ghost" onClick={() => setSelectedPlaylist(null)}><Icon name="back" size={14} /> Back</button>
                      <span className="ellipsis" style={{ fontWeight: 600 }}>{selectedPlaylist.name}</span>
                      <button type="button" className="btn primary" style={{ marginLeft: 'auto' }} onClick={() => void playUri({ context_uri: selectedPlaylist.uri })}>Play</button>
                    </div>
                    {playlistTracks.map((t, i) => (
                      <button key={`${t.uri}-${i}`} type="button" className="btn ghost" style={{ justifyContent: 'space-between', textAlign: 'left' }} onClick={() => void playUri({ uri: t.uri })}>
                        <span className="ellipsis">{t.name} · <span className="sub">{t.artist}</span></span>
                        <span className="sub">{formatDurationMs(t.duration_ms)}</span>
                      </button>
                    ))}
                  </div>
                ) : (
                  <>
                    <div>
                      <div className="sub" style={{ marginBottom: 4 }}>Playlists</div>
                      {playlists.map((pl) => (
                        <button key={pl.id} type="button" className="btn ghost" style={{ width: '100%', justifyContent: 'space-between', textAlign: 'left' }} onClick={() => void openPlaylist(pl)}>
                          <span className="ellipsis">{pl.name}</span>
                          {pl.track_count != null && <span className="sub">{pl.track_count}</span>}
                        </button>
                      ))}
                    </div>
                    <div>
                      <div className="sub" style={{ marginBottom: 4 }}>Recently played</div>
                      {recent.map((t, i) => (
                        <button key={`${t.uri}-${i}`} type="button" className="btn ghost" style={{ width: '100%', justifyContent: 'space-between', textAlign: 'left' }} onClick={() => void playUri({ uri: t.uri })}>
                          <span className="ellipsis">{t.name} · <span className="sub">{t.artist}</span></span>
                        </button>
                      ))}
                    </div>
                  </>
                )}
              </div>
            )}
          </div>
        </>
      )}
    </aside>
  );
}
