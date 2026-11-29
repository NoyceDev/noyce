// Projects as folders with their chats nested, newest first. Scratch, temp and per-agent
// folders stay hidden until asked for.
import { useEffect, useMemo, useState } from 'react';
import { type Chat, type Project, isHiddenProject } from '../data/source';
import { Confirm } from '../ui/Confirm';
import { ago } from '../ui/format';
import { Icon } from '../ui/Icon';

const PER_PROJECT = 5;

type Group = { project: string; chats: Chat[]; latest: number };

export function Sidebar({ chats, projects, width, view, chatId, onNavigate, onOpenChat, onSettings, onNewChatIn, onArchive, onDeleteChats }: {
  chats: Chat[] | null;
  width: number;
  view: string;
  chatId: string | null;
  onNavigate: (view: string) => void;
  onOpenChat: (id: string) => void;
  onSettings: () => void;
  projects: Project[];
  onNewChatIn: (p: Project) => void;
  onArchive: (p: Project, archived: boolean) => void;
  onDeleteChats: (chats: Chat[]) => void;
}) {
  const [showHidden, setShowHidden] = useState(false);
  const [open, setOpen] = useState<Record<string, boolean>>({});
  const [expanded, setExpanded] = useState<Record<string, boolean>>({});
  const [menuFor, setMenuFor] = useState<string | null>(null);
  const [confirm, setConfirm] = useState<Group | null>(null);
  useEffect(() => {
    if (!menuFor) return;
    const close = (e: Event) => {
      if (e instanceof KeyboardEvent ? e.key === 'Escape' : !(e.target as HTMLElement).closest('.folder-menu')) setMenuFor(null);
    };
    window.addEventListener('pointerdown', close);
    window.addEventListener('keydown', close);
    return () => { window.removeEventListener('pointerdown', close); window.removeEventListener('keydown', close); };
  }, [menuFor]);
  const byName = useMemo(() => new Map(projects.map((p) => [p.name, p])), [projects]);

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
    const hide = (g: Group) => isHiddenProject(g.project) || Boolean(byName.get(g.project)?.archived);
    const hidden = all.filter(hide);
    return { groups: showHidden ? all : all.filter((g) => !hide(g)), hiddenCount: hidden.length };
  }, [chats, showHidden, byName]);

  return (
    <nav className="sidebar" style={{ width }} aria-label="Projects and chats">
      <button type="button" className="nav-row" aria-current={view === 'home' ? 'page' : undefined} onClick={() => onNavigate('home')}>
        <Icon name="plus" />New chat
      </button>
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
              <div className="folder-row">
                <button type="button" className="folder" aria-expanded={isOpen} onClick={() => setOpen({ ...open, [g.project]: !isOpen })}>
                  <Icon name="folder" />
                  <span className="title ellipsis grow">{g.project}{byName.get(g.project)?.archived ? <span className="faint"> · archived</span> : null}</span>
                </button>
                {byName.get(g.project) && (
                  <span className="folder-actions">
                    <button type="button" className="icon-btn" aria-label={`New chat in ${g.project}`} onClick={() => onNewChatIn(byName.get(g.project)!)}><Icon name="plus" size={15} /></button>
                    <button type="button" className="icon-btn" aria-label={`More for ${g.project}`} aria-haspopup="menu" aria-expanded={menuFor === g.project} onClick={() => setMenuFor(menuFor === g.project ? null : g.project)}><Icon name="more" size={15} /></button>
                  </span>
                )}
                {menuFor === g.project && byName.get(g.project) && (
                  <div className="menu folder-menu" role="menu" style={{ right: 4, top: 34, minWidth: 220 }}>
                    <button type="button" role="menuitem" className="menu-item" onClick={() => { const p = byName.get(g.project)!; setMenuFor(null); onArchive(p, !p.archived); }}>
                      <span className="grow">{byName.get(g.project)!.archived ? 'Restore project' : 'Archive project'}</span>
                    </button>
                    <button type="button" role="menuitem" className="menu-item danger" onClick={() => { setMenuFor(null); setConfirm(g); }}>
                      <span className="grow">Delete chats...</span>
                    </button>
                  </div>
                )}
              </div>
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
            {hiddenCount} archived, scratch and agent {hiddenCount === 1 ? 'folder' : 'folders'} hidden
          </button>
        )}
      </div>

      <button type="button" className="nav-row" style={{ height: 40 }} onClick={onSettings}><Icon name="settings" />Settings</button>
      {confirm && (
        <Confirm
          title={`Delete ${confirm.chats.length} ${confirm.chats.length === 1 ? 'chat' : 'chats'} in ${confirm.project}?`}
          body="Their messages are removed from Gnomcode. Your usage totals stay the same, and the agents keep their own history."
          action="Delete chats"
          onCancel={() => setConfirm(null)}
          onConfirm={() => { onDeleteChats(confirm.chats); setConfirm(null); }}
        />
      )}
    </nav>
  );
}
