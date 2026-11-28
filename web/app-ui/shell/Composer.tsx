// The message box. The agent picker shows every provider's limits where you choose.
import { useEffect, useRef, useState } from 'react';
import type { Project, ProviderLimits } from '../data/source';
import { leftTone, when } from '../ui/format';
import { Icon } from '../ui/Icon';

function leftText(p: ProviderLimits): string {
  const pct = p.headline?.leftPct;
  return pct == null ? p.note || 'Unknown' : `${Math.round(pct)}% left`;
}

export function Composer({ limits, agent, onAgent, project, placeholder, onSend, running = false, onStop, chips = true, projects = [], onProject, onChooseFolder, busy = false }: {
  limits: ProviderLimits[] | null;
  agent: string;
  onAgent: (provider: string) => void;
  project: string | null;
  placeholder: string;
  onSend: (text: string) => void;
  running?: boolean;
  onStop?: () => void;
  /** Where a new chat runs; hidden inside an existing chat. */
  chips?: boolean;
  projects?: Project[];
  onProject?: (p: Project) => void;
  /** Present only where the desktop can show a folder picker. */
  onChooseFolder?: () => void;
  busy?: boolean;
}) {
  const [text, setText] = useState('');
  const [menu, setMenu] = useState(false);
  const [usage, setUsage] = useState(false);
  const [folders, setFolders] = useState(false);
  const box = useRef<HTMLDivElement>(null);
  const area = useRef<HTMLTextAreaElement>(null);
  const current = limits?.find((p) => p.provider === agent) || null;

  useEffect(() => {
    if (!menu && !folders) return;
    const close = (e: Event) => {
      if (e instanceof KeyboardEvent ? e.key === 'Escape' : !box.current?.contains(e.target as Node)) {
        setMenu(false);
        setUsage(false);
        setFolders(false);
      }
    };
    window.addEventListener('pointerdown', close);
    window.addEventListener('keydown', close);
    return () => {
      window.removeEventListener('pointerdown', close);
      window.removeEventListener('keydown', close);
    };
  }, [menu, folders]);

  // Grow with the text up to the CSS max height.
  useEffect(() => {
    const el = area.current;
    if (!el) return;
    el.style.height = 'auto';
    el.style.height = `${el.scrollHeight}px`;
  }, [text]);

  const send = () => {
    const value = text.trim();
    if (!value) return;
    onSend(value);
    setText('');
  };

  return (
    <div ref={box} style={{ position: 'relative' }}>
      {menu && (
        <div className="menu" role="menu" aria-label="Agent" style={{ left: 0, bottom: 'calc(100% + 8px)', width: 360 }}>
          <div className="label">Agent</div>
          {(limits || []).map((p) => (
            <button key={p.provider} type="button" role="menuitemradio" aria-checked={p.provider === agent} className="menu-item" data-active={p.provider === agent} onClick={() => { onAgent(p.provider); setMenu(false); setUsage(false); }}>
              <span className="grow">{p.name}{p.plan && <span className="sub"> {p.plan}</span>}</span>
              <span className={`sub left ${leftTone(p.headline?.leftPct ?? null)}`}>{leftText(p)}</span>
              <span style={{ width: 16, color: 'var(--accent)' }}>{p.provider === agent && <Icon name="check" />}</span>
            </button>
          ))}
          <hr />
          <button type="button" className="menu-item" data-active={usage} aria-expanded={usage} onClick={() => setUsage((v) => !v)}>
            <span className="grow">Limits for every agent</span>
            <Icon name="chevronRight" size={14} />
          </button>
          {usage && (
            <div className="menu" aria-label="Limits" style={{ left: 'calc(100% + 8px)', bottom: 0, width: 330 }}>
              {(limits || []).map((p) => (
                <div key={p.provider} className="limit">
                  <div className="name">{p.name}</div>
                  {p.windows.length === 0 && <div className="line"><span className="grow">{p.note}</span></div>}
                  {p.windows.map((w, i) => (
                    <div key={i} className="line">
                      <span className="grow">{w.label}{w.runsOutAt ? ` · runs out ~${when(w.runsOutAt)}` : w.resetsAt ? ` · resets ${when(w.resetsAt)}` : ''}</span>
                      <span className={`left ${leftTone(w.leftPct)}`}>{w.leftPct == null ? 'unknown' : `${Math.round(w.leftPct)}% left`}</span>
                    </div>
                  ))}
                </div>
              ))}
              <div className="foot">Run-out times are estimates at your current pace.</div>
            </div>
          )}
        </div>
      )}

      {folders && (
        <div className="menu" role="menu" aria-label="Folder" style={{ left: 0, bottom: 'calc(100% + 8px)', width: 320, maxHeight: 360, overflowY: 'auto' }}>
          <div className="label">Run in</div>
          {projects.length === 0 && <div className="foot">No recent project folders.</div>}
          {projects.map((p) => (
            <button key={p.folder} type="button" role="menuitemradio" aria-checked={p.name === project} className="menu-item" data-active={p.name === project} title={p.folder} onClick={() => { onProject?.(p); setFolders(false); }}>
              <Icon name="folder" /><span className="grow ellipsis">{p.name}</span>
            </button>
          ))}
          {onChooseFolder && (
            <>
              <hr />
              <button type="button" className="menu-item" onClick={() => { setFolders(false); onChooseFolder(); }}><span className="grow">Choose another folder...</span></button>
            </>
          )}
        </div>
      )}

      <div className="composer">
        {chips && (
          <div className="chips">
            <button type="button" className="chip"><Icon name="computer" size={15} />This computer</button>
            <button type="button" className="chip" aria-haspopup="menu" aria-expanded={folders} onClick={() => setFolders((v) => !v)}><Icon name="folder" size={15} />{project || 'Choose a folder'}<Icon name="chevronDown" size={13} /></button>
          </div>
        )}
        <label htmlFor="composer-input" className="sr">Message</label>
        <textarea
          id="composer-input"
          ref={area}
          rows={1}
          value={text}
          placeholder={placeholder}
          onChange={(e) => setText(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === 'Enter' && !e.shiftKey) {
              e.preventDefault();
              send();
            }
          }}
        />
        <div className="bar">
          <button type="button" className="icon-btn" aria-label="Attach files"><Icon name="plus" size={17} /></button>
          <button type="button" className="model-btn" aria-haspopup="menu" aria-expanded={menu} onClick={() => setMenu((v) => !v)}>
            {current?.name || 'Choose an agent'}
            {current && <span className="sub">· {leftText(current)}</span>}
            <Icon name="chevronDown" size={14} />
          </button>
          <span className="grow" />
          {running && !text.trim() && onStop ? (
            <button type="button" className="send stop" aria-label="Stop the agent" onClick={onStop}><span className="stop-square" /></button>
          ) : (
            <button type="button" className="send" aria-label={running ? 'Queue message' : 'Send'} disabled={!text.trim() || busy} onClick={send}><Icon name="send" size={17} /></button>
          )}
        </div>
      </div>
    </div>
  );
}
