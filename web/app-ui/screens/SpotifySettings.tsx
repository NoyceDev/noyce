import { useEffect, useState } from 'react';
import type { DesktopApi } from '../data/source';
import { copyText } from '../ui/Copy';
import { AskButton } from '../ui/Confirm';
import { Icon } from '../ui/Icon';
import { SkSettings } from '../ui/Skeleton';
import { desktopSpotifyBridge, isValidSpotifyClientId, type SpotifyConfigPublic } from '../ui/spotify';
import { Group, Row } from './Settings';
import { useTransientNotice } from '../ui/live';
import { Toast } from '../ui/Toast';

export function SpotifySettings({ api }: { api: DesktopApi }) {
  const [cfg, setCfg] = useState<SpotifyConfigPublic | null>(null);
  const [loadError, setLoadError] = useState('');
  const [clientId, setClientId] = useState('');
  const [busy, setBusy] = useState<'' | 'save' | 'connect' | 'test' | 'disconnect'>('');
  const [copied, setCopied] = useState(false);
  const toast = useTransientNotice();
  const [, setNotice] = toast;
  const [err, setErr] = useState('');
  const [waiting, setWaiting] = useState(false);

  const load = async () => {
    try {
      const next = await api.get<SpotifyConfigPublic>('spotify/config');
      setCfg(next);
      setClientId(next.client_id || '');
      setLoadError('');
    } catch (e) {
      setLoadError(e instanceof Error ? e.message : 'Could not load Spotify settings.');
    }
  };

  useEffect(() => {
    void load();
  }, [api]);

  // After Connect, watch for the browser sign-in to finish (up to five minutes).
  useEffect(() => {
    if (!waiting) return;
    const started = Date.now();
    const id = window.setInterval(() => {
      if (Date.now() - started > 300_000) { setWaiting(false); return; }
      void api.get<SpotifyConfigPublic>('spotify/config').then((next) => {
        if (!next.connected) return;
        setCfg(next);
        setWaiting(false);
        setNotice('Connected to Spotify.');
      }).catch(() => undefined);
    }, 2000);
    return () => window.clearInterval(id);
  }, [waiting, api]);

  if (!cfg && !loadError) return <SkSettings rows={4} />;
  if (loadError && !cfg) {
    return (
      <Group title="Spotify">
        <Row title="Could not load Spotify settings" desc={loadError}>
          <button type="button" className="btn" onClick={() => void load()}>Retry</button>
        </Row>
      </Group>
    );
  }
  if (!cfg) return null;

  const copyRedirectUri = async () => {
    if (await copyText(cfg.redirect_uri)) {
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1800);
    } else {
      setErr('Copy failed. Select and copy the redirect URI manually.');
    }
  };

  const saveConfig = async (): Promise<SpotifyConfigPublic | null> => {
    setErr('');
    setNotice('');
    const trimmed = clientId.trim();
    if (trimmed && !isValidSpotifyClientId(trimmed)) {
      setErr('Client ID must be 16 to 64 letters and digits from your Spotify Developer app.');
      return null;
    }
    setBusy('save');
    try {
      const saved = await api.put<SpotifyConfigPublic>('spotify/config', {
        client_id: trimmed,
        preferred_device_id: cfg?.preferred_device_id ?? null,
      });
      setCfg(saved);
      setNotice('Spotify settings saved.');
      return saved;
    } catch (e) {
      setErr(e instanceof Error ? e.message : 'Could not save Spotify settings.');
      return null;
    } finally {
      setBusy('');
    }
  };

  const connect = async () => {
    setErr('');
    setNotice('');
    let current = cfg;
    if (clientId.trim() !== cfg.client_id) {
      const saved = await saveConfig();
      if (!saved) return;
      current = saved;
    }
    if (!isValidSpotifyClientId(current.client_id)) {
      setErr('Enter your Spotify Client ID first.');
      return;
    }
    setBusy('connect');
    try {
      const { url } = await api.post<{ url: string }>('spotify/oauth/start');
      const external = desktopSpotifyBridge()?.browser?.openExternal;
      if (external) {
        await external(url);
      } else {
        window.open(url, '_blank', 'noopener,noreferrer');
      }
      setWaiting(true);
    } catch (e) {
      setErr(e instanceof Error ? e.message : 'Could not start Spotify sign-in.');
    } finally {
      setBusy('');
    }
  };

  const testConnection = async () => {
    setErr('');
    setNotice('');
    setBusy('test');
    try {
      const res = await api.post<{ ok: boolean; devices_count?: number }>('spotify/test');
      setNotice(`Spotify connected. ${res.devices_count ?? 0} Connect device(s) visible.`);
      await load();
    } catch (e) {
      setErr(e instanceof Error ? e.message : 'Spotify connection test failed.');
    } finally {
      setBusy('');
    }
  };

  const disconnect = async () => {
    setErr('');
    setNotice('');
    setBusy('disconnect');
    try {
      await api.del('spotify/auth');
      setNotice('Disconnected from Spotify.');
      await load();
    } catch (e) {
      setErr(e instanceof Error ? e.message : 'Could not disconnect Spotify.');
    } finally {
      setBusy('');
    }
  };

  return (
    <>
      <Group title="Guided setup (Bring Your Own Client ID)">
        <Row
          title="1. Create a Spotify Developer app"
          desc="Open developer.spotify.com/dashboard and create an app. Spotify's 2026 Development Mode requires an active Spotify Premium subscription for the app owner and allows up to 5 allowlisted users."
        >
          <a
            className="btn ghost"
            href="https://developer.spotify.com/dashboard"
            target="_blank"
            rel="noopener noreferrer"
          >
            Open Dashboard <Icon name="external" size={14} />
          </a>
        </Row>
        <Row
          title="2. Add this Redirect URI in your Spotify app"
          desc={
            <>
              <code className="mono">{cfg.redirect_uri}</code>
              <span className="sub" style={{ display: 'block', marginTop: 4 }}>
                If you run Noyce on a non-default port, register that exact redirect URI in your Spotify app settings.
              </span>
            </>
          }
        >
          <button type="button" className="btn" onClick={() => void copyRedirectUri()}>
            <Icon name="copy" size={14} /> {copied ? 'Copied' : 'Copy URI'}
          </button>
        </Row>
        <Row
          title="3. Spotify Client ID"
          desc="Paste the Client ID from your Spotify app settings (PKCE needs no client secret)."
        >
          <input
            type="text"
            className="input"
            aria-label="Spotify Client ID"
            placeholder="e.g. 0123456789abcdef0123456789abcdef"
            value={clientId}
            onChange={(e) => setClientId(e.target.value)}
            style={{ width: 280 }}
          />
        </Row>
        <Row
          title="4. Save and sign in with PKCE"
          desc={cfg.connected ? 'Status: Connected to Spotify' : cfg.has_tokens ? 'Status: Tokens saved (check Client ID)' : 'Status: Not connected'}
        >
          <div style={{ display: 'flex', gap: 8, flexWrap: 'wrap' }}>
            <button type="button" className="btn" disabled={busy !== ''} onClick={() => void saveConfig()}>
              {busy === 'save' ? 'Saving...' : 'Save'}
            </button>
            <button type="button" className="btn primary" disabled={busy !== ''} onClick={() => void connect()}>
              {busy === 'connect' ? 'Opening...' : cfg.connected ? 'Reconnect' : 'Connect Spotify'}
            </button>
            <button type="button" className="btn ghost" disabled={busy !== ''} onClick={() => void load()}>
              Refresh status
            </button>
            {cfg.has_tokens && (
              <>
                <button type="button" className="btn" disabled={busy !== ''} onClick={() => void testConnection()}>
                  {busy === 'test' ? 'Testing...' : 'Test'}
                </button>
                <AskButton className="btn danger" disabled={busy !== ''} title="Disconnect Spotify?" body="Noyce forgets this sign-in. You can connect again with the same Client ID." action="Disconnect" onConfirm={disconnect}>
                  {busy === 'disconnect' ? 'Disconnecting...' : 'Disconnect'}
                </AskButton>
              </>
            )}
          </div>
        </Row>
        {waiting && <Row title="Status" desc={<span role="status">Finish signing in with Spotify in your browser. This page updates when you are done.</span>} />}
        <Toast of={toast} />
        {err && (
          <Row title="Error" desc={<span role="alert" style={{ color: 'var(--danger, #e5534b)' }}>{err}</span>} />
        )}
      </Group>
      <Group title="Privacy and local fallback">
        <Row
          title="Desktop-only in this build"
          desc="Spotify sign-in tokens stay on this computer, in the system keychain (or a private file where there is none), and are never synced to your Noyce account or Remote phones. When disconnected or offline, the status bar player falls back to your computer's local OS media controls."
        />
      </Group>
    </>
  );
}
