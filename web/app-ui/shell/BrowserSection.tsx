import { Select, SelectOption } from '../ui/Select';
import { useState } from 'react';
import type { Chat, Source } from '../data/source';
import { Icon } from '../ui/Icon';

interface DesktopBrowserBridge {
  open(opts: { workspaceKey: string; url: string; bounds: { x: number; y: number; width: number; height: number } }): Promise<{ url: string; partition: string }>;
  navigate(url: string): Promise<string>;
  setDesignMode(enabled: boolean): Promise<boolean>;
  inspectLast(includeScreenshot: boolean): Promise<{
    selector: string;
    tagName: string;
    markup: string;
    styles: Record<string, string>;
    screenshotDataUrl?: string;
  } | null>;
  close(): Promise<void>;
}

function getBridge(): DesktopBrowserBridge | null {
  if (typeof window === 'undefined') return null;
  const api = (window as unknown as { gnomcodeDesktop?: { browser?: DesktopBrowserBridge } }).gnomcodeDesktop;
  return api?.browser ?? null;
}

export function BrowserSection({ source, chat, onToast, onOpenPane }: {
  source: Source;
  chat: Chat;
  onToast: (message: string) => void;
  onOpenPane?: (url: string) => void;
}) {
  const [open, setOpen] = useState(false);
  const [url, setUrl] = useState('http://localhost:3000');
  const [activeUrl, setActiveUrl] = useState<string | null>(null);
  const [designMode, setDesignMode] = useState(false);
  const [includeShot, setIncludeShot] = useState(false);
  const [inspected, setInspected] = useState<{
    selector: string;
    tagName: string;
    markup: string;
    styles: Record<string, string>;
    screenshotDataUrl?: string;
  } | null>(null);
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);

  const bridge = getBridge();
  const [remoteSession, setRemoteSession] = useState<{
    host_device: string;
    approved_origin: string;
    current_url: string;
    viewport: { width: number; height: number };
    frame_seq: number;
    last_latency_ms: number;
  } | null>(null);
  const [remoteStopped, setRemoteStopped] = useState('');
  const [pwPreset, setPwPreset] = useState<'desktop' | 'mobile' | 'tablet'>('desktop');
  const [pwEnabled, setPwEnabled] = useState(false);
  const [pwResult, setPwResult] = useState<string>('');

  const configurePlaywright = async (enable: boolean) => {
    setError('');
    try {
      await source.command({
        type: 'playwright_configure',
        enabled: enable,
        device_preset: pwPreset,
        approved_origin: url.trim(),
      }, 'playwright_configure_ack', 5000);
      setPwEnabled(enable);
      if (!enable) setPwResult('Playwright MCP preset removed.');
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : 'Could not update Playwright preset');
    }
  };

  const runPlaywrightQa = async () => {
    setBusy(true);
    setError('');
    try {
      const reply = await source.command({
        type: 'playwright_run',
        target_url: url.trim(),
        device_preset: pwPreset,
      }, 'playwright_run_ack', 15000);
      const vp = reply.viewport as { width: number; height: number } | undefined;
      setPwResult(`QA ${String(reply.status)} (${vp?.width ?? 1280}x${vp?.height ?? 800}) · console errors: ${(reply.console_errors as unknown[] | undefined)?.length ?? 0}`);
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : 'Playwright QA failed');
    } finally {
      setBusy(false);
    }
  };

  const startRemoteDesign = async () => {
    setBusy(true);
    setError('');
    setRemoteStopped('');
    try {
      const reply = await source.command({
        type: 'remote_design_start',
        session_id: chat.id,
        url: url.trim(),
        viewport: { width: 1280, height: 800 },
      }, 'remote_design_started', 10000);
      setRemoteSession(reply.session as typeof remoteSession);
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : 'Could not start Remote Design Mode');
    } finally {
      setBusy(false);
    }
  };

  const revokeRemoteDesign = async () => {
    setError('');
    try {
      const reply = await source.command({ type: 'remote_design_revoke', session_id: chat.id }, 'remote_design_stopped', 10000);
      setRemoteSession(null);
      setRemoteStopped(`Session stopped (${String(reply.reason || 'revoked')}). Use manual file/screenshot attachment in the composer as fallback.`);
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : 'Could not revoke session');
    }
  };

  const openOrNavigate = async () => {
    if (!bridge) return;
    setBusy(true);
    setError('');
    try {
      if (!activeUrl) {
        const res = await bridge.open({
          workspaceKey: chat.workspace || chat.project || chat.id,
          url: url.trim(),
          bounds: { x: 40, y: 80, width: 640, height: 480 },
        });
        setActiveUrl(res.url);
      } else {
        const next = await bridge.navigate(url.trim());
        setActiveUrl(next);
      }
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : 'Could not open URL');
    } finally {
      setBusy(false);
    }
  };

  const toggleDesign = async () => {
    if (!bridge || !activeUrl) return;
    setError('');
    try {
      const next = await bridge.setDesignMode(!designMode);
      setDesignMode(next);
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : 'Could not toggle Design Mode');
    }
  };

  const inspect = async () => {
    if (!bridge || !activeUrl) return;
    setError('');
    try {
      const res = await bridge.inspectLast(includeShot);
      if (!res) {
        setError('Click an element in the embedded browser first.');
        return;
      }
      setInspected(res);
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : 'Could not inspect element');
    }
  };

  const closeBrowser = async () => {
    if (!bridge) return;
    await bridge.close().catch(() => undefined);
    setActiveUrl(null);
    setDesignMode(false);
    setInspected(null);
  };

  const sendInspectedToChat = async () => {
    if (!inspected) return;
    const styleLines = Object.entries(inspected.styles).map(([k, v]) => `${k}: ${v}`).join('; ');
    const payload = `[Design Mode] ${inspected.selector}\nStyles: ${styleLines}\nMarkup:\n\`\`\`html\n${inspected.markup}\n\`\`\``;
    try {
      await source.send(chat.id, payload);
      onToast('Sent inspected element to chat');
      setInspected(null);
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : 'Could not send to chat');
    }
  };

  return (
    <div>
      <button type="button" className="ov-row" aria-expanded={open} onClick={() => setOpen((v) => !v)}>
        <Icon name="open" /><span className="grow">Browser tools</span>
        <span className="meta">{activeUrl ? 'open' : 'Design Mode'}</span>
      </button>
      {open && (
        <div style={{ display: 'grid', gap: 8, padding: '6px 4px 10px' }}>
          {!bridge ? (
            <div style={{ display: 'grid', gap: 'var(--s2)' }}>
              <p className="faint small" style={{ margin: 0 }}>
                Paired Remote Design Mode streams host-approved local previews over E2EE. Use composer attachments for manual screenshots.
              </p>
              <div className="row" style={{ gap: 'var(--s2)' }}>
                <input type="url" aria-label="Approved preview URL" value={url} onChange={(e) => setUrl(e.target.value)} disabled={busy} style={{ flex: 1 }} />
                <button type="button" className="btn sm" disabled={busy || !url.trim()} onClick={() => { void startRemoteDesign(); }}>
                  {remoteSession ? 'Restart' : 'Start remote'}
                </button>
                {remoteSession && (
                  <button type="button" className="btn sm" onClick={() => { void revokeRemoteDesign(); }}>Revoke</button>
                )}
              </div>
              {remoteSession && (
                <div style={{ border: '1px solid var(--border)', borderRadius: 8, padding: 8, display: 'grid', gap: 4 }}>
                  <span className="small">Host: <strong>{remoteSession.host_device}</strong> · {remoteSession.approved_origin}</span>
                  <span className="faint small">Frame #{remoteSession.frame_seq} · {remoteSession.viewport.width}x{remoteSession.viewport.height} · {remoteSession.last_latency_ms}ms</span>
                </div>
              )}
              {remoteStopped && <p className="faint small" role="status" style={{ margin: 0 }}>{remoteStopped}</p>}
              {error && <p className="error" role="alert" style={{ margin: 0 }}>{error}</p>}
            </div>
          ) : (
            <>
              <div className="row" style={{ gap: 'var(--s2)' }}>
                <input type="url" aria-label="Browser URL" value={url} onChange={(e) => setUrl(e.target.value)} disabled={busy} style={{ flex: 1 }} />
                <button type="button" className="btn sm" disabled={busy || !url.trim()} onClick={() => { void openOrNavigate(); }}>
                  {activeUrl ? 'Go' : 'Open'}
                </button>
                {activeUrl && <button type="button" className="btn sm" onClick={() => { void closeBrowser(); }}>Close</button>}
              </div>
              {activeUrl && (
                <div className="row" style={{ gap: 'var(--s2)', flexWrap: 'wrap', alignItems: 'center' }}>
                  <button type="button" className="btn sm" aria-pressed={designMode} onClick={() => { void toggleDesign(); }}>
                    {designMode ? 'Design Mode: On' : 'Design Mode'}
                  </button>
                  <button type="button" className="btn sm" onClick={() => { void inspect(); }}>Inspect selected</button>
                  <label className="small row" style={{ gap: 4, alignItems: 'center' }}>
                    <input className="control-check" type="checkbox" checked={includeShot} onChange={(e) => setIncludeShot(e.target.checked)} />
                    Screenshot
                  </label>
                </div>
              )}
              {error && <p className="error" role="alert" style={{ margin: 0 }}>{error}</p>}
              {inspected && (
                <div style={{ border: '1px solid var(--border)', borderRadius: 8, padding: 8, display: 'grid', gap: 'var(--s2)' }}>
                  <strong className="ellipsis">{inspected.selector}</strong>
                  <pre style={{ margin: 0, fontSize: '0.8em', overflow: 'auto', maxHeight: 120 }}>{inspected.markup}</pre>
                  {inspected.screenshotDataUrl && (
                    <img src={inspected.screenshotDataUrl} alt={`Cropped capture of ${inspected.selector}`} style={{ maxWidth: '100%', borderRadius: 4 }} />
                  )}
                  <div className="row" style={{ gap: 'var(--s2)' }}>
                    <button type="button" className="btn sm" disabled={chat.managed === false} onClick={() => { void sendInspectedToChat(); }}>
                      Send to chat
                    </button>
                    <button type="button" className="btn sm" onClick={() => setInspected(null)}>Discard</button>
                  </div>
                </div>
              )}
            </>
          )}
          <div style={{ borderTop: '1px solid var(--border)', paddingTop: 8, display: 'grid', gap: 'var(--s2)' }}>
            <div className="row" style={{ gap: 'var(--s2)', flexWrap: 'wrap', alignItems: 'center' }}>
              <Select aria-label="Playwright device preset" style={{ minHeight: 28 }} value={pwPreset} onValueChange={(nextValue) => setPwPreset(nextValue as 'desktop' | 'mobile' | 'tablet')}>
                <SelectOption value="desktop">Desktop (1280x800)</SelectOption>
                <SelectOption value="mobile">Mobile (390x844)</SelectOption>
                <SelectOption value="tablet">Tablet (768x1024)</SelectOption>
              </Select>
              <button type="button" className="btn sm" onClick={() => { void configurePlaywright(!pwEnabled); }}>
                {pwEnabled ? 'Remove preset' : 'Enable Playwright'}
              </button>
              {pwEnabled && (
                <button type="button" className="btn sm" disabled={busy} onClick={() => { void runPlaywrightQa(); }}>
                  Run QA check
                </button>
              )}
            </div>
            {pwResult && <p className="faint small" style={{ margin: 0 }}>{pwResult}</p>}
          </div>
        </div>
      )}
    </div>
  );
}
