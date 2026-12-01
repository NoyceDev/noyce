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

export function BrowserSection({ source, chat, onToast }: {
  source: Source;
  chat: Chat;
  onToast: (message: string) => void;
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
        <Icon name="open" /><span className="grow">Browser</span>
        <span className="meta">{activeUrl ? 'open' : 'Design Mode'}</span>
      </button>
      {open && (
        <div style={{ display: 'grid', gap: 8, padding: '6px 4px 10px' }}>
          {!bridge ? (
            <p className="ov-empty">Embedded browser and Design Mode require the Gnomcode desktop app.</p>
          ) : (
            <>
              <div className="row" style={{ gap: 6 }}>
                <input type="url" aria-label="Browser URL" value={url} onChange={(e) => setUrl(e.target.value)} disabled={busy} style={{ flex: 1 }} />
                <button type="button" className="btn sm" disabled={busy || !url.trim()} onClick={() => { void openOrNavigate(); }}>
                  {activeUrl ? 'Go' : 'Open'}
                </button>
                {activeUrl && <button type="button" className="btn sm" onClick={() => { void closeBrowser(); }}>Close</button>}
              </div>
              {activeUrl && (
                <div className="row" style={{ gap: 6, flexWrap: 'wrap', alignItems: 'center' }}>
                  <button type="button" className="btn sm" aria-pressed={designMode} onClick={() => { void toggleDesign(); }}>
                    {designMode ? 'Design Mode: On' : 'Design Mode'}
                  </button>
                  <button type="button" className="btn sm" onClick={() => { void inspect(); }}>Inspect selected</button>
                  <label className="small row" style={{ gap: 4, alignItems: 'center' }}>
                    <input type="checkbox" checked={includeShot} onChange={(e) => setIncludeShot(e.target.checked)} />
                    Screenshot
                  </label>
                </div>
              )}
              {error && <p className="error" role="alert" style={{ margin: 0 }}>{error}</p>}
              {inspected && (
                <div style={{ border: '1px solid var(--border)', borderRadius: 8, padding: 8, display: 'grid', gap: 6 }}>
                  <strong className="ellipsis">{inspected.selector}</strong>
                  <pre style={{ margin: 0, fontSize: '0.8em', overflow: 'auto', maxHeight: 120 }}>{inspected.markup}</pre>
                  {inspected.screenshotDataUrl && (
                    <img src={inspected.screenshotDataUrl} alt={`Cropped capture of ${inspected.selector}`} style={{ maxWidth: '100%', borderRadius: 4 }} />
                  )}
                  <div className="row" style={{ gap: 6 }}>
                    <button type="button" className="btn sm" disabled={chat.managed === false} onClick={() => { void sendInspectedToChat(); }}>
                      Send to chat
                    </button>
                    <button type="button" className="btn sm" onClick={() => setInspected(null)}>Discard</button>
                  </div>
                </div>
              )}
            </>
          )}
        </div>
      )}
    </div>
  );
}
