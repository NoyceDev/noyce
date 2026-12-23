// A plugin's web panel as a workspace pane ("plugin:<plugin>:<panel>"). The panel runs in a
// sandboxed frame with an opaque origin (allow-scripts only), served by the desktop with a strict
// content policy, and reaches Noyce only through postMessage calls checked against the
// permissions the person approved. A panel that navigates away is disconnected.
import { effectiveLight } from '../../lib/theme';
import { type CSSProperties, type ReactNode, useEffect, useMemo, useRef, useState } from 'react';
import { useViewportMenu } from './use-viewport-menu';
import type { Chat, Source } from '../data/source';
import { answerPanel, type PanelContext, type PluginPanelEntry } from '../data/plugins';
import { PLUGIN_THEME_TOKENS } from '../../lib/theme';
import { agentName } from './format';
import { Icon } from './Icon';
import { usePopoverFocus } from './popover-focus';
import { onMenuKey } from './roving';

/** Most calls a panel may make per second; more are dropped. */
const RATE_LIMIT = 20;

function themeNow(): ReturnType<PanelContext['theme']> {
  const style = getComputedStyle(document.documentElement);
  const colors: Record<string, string> = {};
  for (const token of PLUGIN_THEME_TOKENS) {
    const value = style.getPropertyValue(`--${token}`).trim();
    if (value) colors[token] = value;
  }
  const mode = effectiveLight() ? 'light' : 'dark';
  return { mode, colors };
}

export function PluginPane({ panel, chat, source, position, refreshKey = 0, onClose, layoutControl }: {
  panel: PluginPanelEntry; chat: Chat; source: Source; position?: CSSProperties; refreshKey?: number; onClose: () => void; layoutControl?: ReactNode;
}) {
  const frame = useRef<HTMLIFrameElement>(null);
  const [generation, setGeneration] = useState(0);
  const [cut, setCut] = useState(false);
  const loads = useRef(0);
  const calls = useRef<{ at: number; n: number }>({ at: 0, n: 0 });
  const chatRef = useRef(chat);
  chatRef.current = chat;
  const ctx = useMemo<PanelContext>(() => ({
    chat: () => ({ title: chatRef.current.title || chatRef.current.project, agent: agentName(chatRef.current.agent), project: chatRef.current.project, state: chatRef.current.state }),
    changes: () => source.changes(chatRef.current.id),
    theme: themeNow,
  }), [source]);

  useEffect(() => {
    if (cut) return;
    const onMessage = (event: MessageEvent) => {
      const win = frame.current?.contentWindow;
      // Only this frame, and only while it still shows the panel (a sandboxed frame's origin is "null").
      if (!win || event.source !== win || event.origin !== 'null') return;
      const now = Date.now();
      if (now - calls.current.at > 1000) calls.current = { at: now, n: 0 };
      if (++calls.current.n > RATE_LIMIT) return;
      void answerPanel(event.data, panel.permissions, ctx).then((reply) => {
        if (reply && frame.current?.contentWindow === win && loads.current === 1) win.postMessage(reply, '*');
      });
    };
    window.addEventListener('message', onMessage);
    return () => window.removeEventListener('message', onMessage);
  }, [panel.permissions, ctx, cut, generation]);

  // Tell the panel when the chat's changes may have moved, so it can ask again.
  useEffect(() => {
    if (refreshKey && loads.current === 1) frame.current?.contentWindow?.postMessage({ noyce: 1, event: 'refresh' }, '*');
  }, [refreshKey, chat.id]);

  const reload = () => { loads.current = 0; setCut(false); setGeneration((g) => g + 1); };

  return (
    <section className="panel plugin-pane workspace-tool-panel instance-pane" data-pane={`plugin:${panel.key}`} style={position} aria-label={`${panel.title} panel`}>
      <header className="diff-head plugin-pane-head">
        {layoutControl}
        <span className="grow ellipsis"><b>{panel.title}</b> <span className="faint">{panel.plugin_name}</span></span>
        <button type="button" className="icon-btn" aria-label={`Reload ${panel.title}`} title="Reload panel" onClick={reload}><Icon name="refresh" size={15} /></button>
        <button type="button" className="icon-btn" aria-label={`Close ${panel.title}`} title="Close pane" onClick={onClose}><Icon name="close" size={16} /></button>
      </header>
      {cut ? (
        <div className="plugin-pane-note" role="status">
          <p>This panel tried to open another page, so Noyce disconnected it.</p>
          <button type="button" className="btn primary" onClick={reload}>Reload the panel</button>
        </div>
      ) : panel.url ? (
        <iframe
          key={generation}
          ref={frame}
          className="plugin-pane-frame"
          title={`${panel.title} from ${panel.plugin_name}`}
          src={panel.url}
          sandbox="allow-scripts"
          referrerPolicy="no-referrer"
          onLoad={() => { loads.current += 1; if (loads.current > 1) setCut(true); }}
        />
      ) : (
        <p className="plugin-pane-note" role="status">Plugin panels open in Noyce on your desktop.</p>
      )}
    </section>
  );
}

/** For chats whose agent runs in a terminal (no message box): send a plugin prompt to the agent. */
export function PluginPrompts({ prompts, onSend, sending = false }: { prompts: { plugin: string; name: string; description: string; prompt: string }[]; onSend: (prompt: string) => void; /** A prompt is on its way: the menu waits for it before another can be sent. */ sending?: boolean }) {
  const [open, setOpen] = useState(false);
  const wrap = useRef<HTMLSpanElement>(null);
  const menu = useViewportMenu<HTMLDivElement>(open && !sending);
  usePopoverFocus(open && !sending, () => wrap.current?.querySelector<HTMLElement>('[role="menu"]'));
  if (prompts.length === 0) return null;
  return (
    <span className="plugin-prompts" style={{ position: 'relative' }} ref={wrap}>
      {/* Busy, not disabled: focus comes back to it after a pick, and a disabled button cannot take it. */}
      <button type="button" className="btn" aria-haspopup="menu" aria-expanded={open} aria-disabled={sending || undefined} onClick={() => { if (!sending) setOpen(!open); }}>{sending ? 'Sending...' : 'Prompts'}</button>
      {open && !sending && (
        <div ref={menu} className="menu" role="menu" aria-label="Plugin prompts" style={{ position: 'absolute', bottom: '100%', right: 0, width: 320, zIndex: 20 }}
          onKeyDown={(e) => { if (e.key === 'Escape') setOpen(false); else onMenuKey(e, () => setOpen(false)); }}>
          {prompts.map((p) => (
            <button key={`${p.plugin}:${p.name}`} type="button" role="menuitem" className="menu-item" title={p.prompt} onClick={() => { setOpen(false); onSend(p.prompt); }}>
              <span className="grow ellipsis">/{p.name}</span><span className="sub ellipsis">{p.description}</span>
            </button>
          ))}
        </div>
      )}
    </span>
  );
}
