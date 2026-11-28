// Projects as folders with their chats nested, newest first. Scratch, temp and per-agent
// folders stay hidden until asked for.
import { useMemo, useState } from 'react';
import { type Chat, isHiddenProject } from '../data/source';
import { ago } from '../ui/format';
import { Icon } from '../ui/Icon';

const PER_PROJECT = 5;

type Group = { project: string; chats: Chat[]; latest: number };

export function Sidebar({ chats, width, view, chatId, onNavigate, onOpenChat, onSettings }: {
  chats: Chat[] | null;
  width: number;
  view: string;
  chatId: string | null;
  onNavigate: (view: string) => void;
  onOpenChat: (id: string) => void;
  onSettings: () => void;
}) {
  const [showHidden, setShowHidden] = useState(false);
  const [open, setOpen] = useState<Record<string, boolean>>({});
  const [expanded, setExpanded] = useState<Record<string, boolean>>({});

  const { groups, hiddenCount } = useMemo(() => {
    const map = new Map<string, Group>();
    for (const c of chats || []) {
      const g = map.get(c.project) || { project: c.project, chats: [], latest: 0 };
      g.chats.push(c);
      g.latest = Math.max(g.latest, Date.parse(c.lastAt) || 0);
      map.set(c.project, g);
    }
    const all = [...map.values()].sort((a, b) => b.latest - a.latest);
    for (const g of all) g.chats.sort((a, b) => (Date.parse(b.lastAt) || 0) - (Date.parse(a.lastAt) || 0));
    const hidden = all.filter((g) => isHiddenProject(g.project));
    return { groups: showHidden ? all : all.filter((g) => !isHiddenProject(g.project)), hiddenCount: hidden.length };
  }, [chats, showHidden]);

  return (
    <nav className="sidebar" style={{ width }} aria-label="Projects and chats">
      <button type="button" className="new-chat" onClick={() => onNavigate('home')}>
        <Icon name="plus" />New chat
      </button>
      <div style={{ height: 10 }} />
      <button type="button" className="nav-row" aria-current={view === 'insights' ? 'page' : undefined} onClick={() => onNavigate('insights')}><Icon name="insights" />Insights</button>
      <button type="button" className="nav-row" aria-current={view === 'automations' ? 'page' : undefined} onClick={() => onNavigate('automations')}><Icon name="clock" />Automations</button>

      <div className="section-head">
        <span>Projects</span>
        <button type="button" className="icon-btn" aria-pressed={showHidden} aria-label={showHidden ? 'Hide scratch and agent folders' : 'Show scratch and agent folders'} onClick={() => setShowHidden((v) => !v)}>
          <Icon name="filter" size={15} />
        </button>
      </div>

      <div className="tree">
        {chats === null && Array.from({ length: 8 }, (_, i) => <div key={i} className="skeleton" />)}
        {chats !== null && groups.length === 0 && <p className="empty">No chats yet. Start one with New chat.</p>}
        {groups.map((g, i) => {
          const isOpen = open[g.project] ?? i < 3;
          const list = expanded[g.project] ? g.chats : g.chats.slice(0, PER_PROJECT);
          return (
            <div key={g.project}>
              <button type="button" className="folder" aria-expanded={isOpen} onClick={() => setOpen({ ...open, [g.project]: !isOpen })}>
                <Icon name="folder" />
                <span className="title" style={{ flex: 1, overflow: 'hidden', textOverflow: 'ellipsis' }}>{g.project}</span>
              </button>
              {isOpen && list.map((c) => (
                <button key={c.id} type="button" className="chat-row" aria-current={chatId === c.id ? 'page' : undefined} onClick={() => onOpenChat(c.id)}>
                  <span className={`dot ${c.state === 'idle' ? 'none' : c.state}`} aria-label={c.state === 'idle' ? undefined : c.state === 'running' ? 'Running' : 'Needs you'} />
                  <span className="title">{c.title}</span>
                  <span className="when">{ago(c.lastAt)}</span>
                </button>
              ))}
              {isOpen && g.chats.length > PER_PROJECT && !expanded[g.project] && (
                <button type="button" className="hidden-note" style={{ paddingLeft: 40 }} onClick={() => setExpanded({ ...expanded, [g.project]: true })}>
                  Show {g.chats.length - PER_PROJECT} more
                </button>
              )}
            </div>
          );
        })}
        {!showHidden && hiddenCount > 0 && (
          <button type="button" className="hidden-note" onClick={() => setShowHidden(true)}>
            {hiddenCount} scratch and agent {hiddenCount === 1 ? 'folder' : 'folders'} hidden
          </button>
        )}
      </div>

      <button type="button" className="nav-row" style={{ height: 40 }} onClick={onSettings}><Icon name="settings" />Settings</button>
    </nav>
  );
}
