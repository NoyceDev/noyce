import { useEffect, useState } from 'react';
import type { Source } from '../data/source';
import { spotifyArtProxyPath } from './spotify';

/** Fetches Spotify CDN art through the authenticated daemon proxy as a blob URL. */
export function SpotifyArt({
  source,
  url,
  className,
}: {
  source: Source;
  url?: string | null;
  className?: string;
}) {
  const [blobUrl, setBlobUrl] = useState<string | null>(null);
  const proxyPath = spotifyArtProxyPath(url);

  useEffect(() => {
    if (!proxyPath || !source.desktop?.file) {
      setBlobUrl(null);
      return;
    }
    let cancelled = false;
    let created: string | null = null;
    void source.desktop.file(proxyPath).then((blob) => {
      if (cancelled) return;
      created = URL.createObjectURL(blob);
      setBlobUrl(created);
    }).catch(() => {
      if (!cancelled) setBlobUrl(null);
    });
    return () => {
      cancelled = true;
      if (created) URL.revokeObjectURL(created);
    };
  }, [source, proxyPath]);

  if (!blobUrl) return null;
  return <img className={className} src={blobUrl} alt="" />;
}
