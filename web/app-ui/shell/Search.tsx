// Find a chat by title or project. Opens from the title bar search button or Ctrl/Cmd+K.
import { useEffect, useMemo, useRef, useState } from 'react';
import type { Chat } from '../data/source';
import { Icon } from '../ui/Icon';

type SearchCommand = { title: string; action: () => void };

export function Search({ chats, commands = [], onOpen, onClose }: { chats: Chat[]; commands?: SearchCommand[]; onOpen: (id: string) => void; onClose: () => void }) {
  const [query, setQuery] = useState('');
  const [active, setActive] = useState(0);
  const input = useRef<HTMLInputElement>(null);

  useEffect(() => {
    const before = document.activeElement as HTMLElement | null;
    input.current?.focus();
    return () => before?.focus();
  }, []);

  const results = useMemo(() => {
    const q = query.trim().toLowerCase();
    const sorted = [...chats].sort((a, b) => (Date.parse(b.lastAt) || 0) - (Date.parse(a.lastAt) || 0));
    const matches = sorted.filter((c) => `${c.title} ${c.project}`.toLowerCase().includes(q))
      .map((chat) => ({ id: chat.id, title: chat.title, detail: chat.project, action: () => onOpen(chat.id) }));
    const actions = commands.filter((command) => q && command.title.toLowerCase().includes(q))
      .map((command) => ({ id: command.title, title: command.title, detail: 'Layout', action: command.action }));
    return [...actions, ...matches].slice(0, 50);
  }, [chats, commands, onOpen, query]);

  useEffect(() => setActive(0), [query]);

  const open = (result: (typeof results)[number] | undefined) => { if (result) { result.action(); onClose(); } };

  return (
    <div className="modal-backdrop search-backdrop" onPointerDown={(e) => { if (e.target === e.currentTarget) onClose(); }}>
      <div className="modal search" role="dialog" aria-modal="true" aria-label="Search chats" onKeyDown={(e) => { if (e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); onClose(); } }}>
        <div className="search-field">
          <Icon name="search" size={16} />
          <input
            ref={input}
            value={query}
            placeholder={commands.length ? "Search chats, projects and commands" : "Search chats and projects"}
            aria-label={commands.length ? "Search chats, projects and commands" : "Search chats and projects"}
            aria-controls="search-results"
            aria-activedescendant={results[active] ? `search-${active}` : undefined}
            onChange={(e) => setQuery(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === 'ArrowDown') { e.preventDefault(); setActive((i) => Math.max(0, Math.min(i + 1, results.length - 1))); }
              else if (e.key === 'ArrowUp') { e.preventDefault(); setActive((i) => Math.max(i - 1, 0)); }
              else if (e.key === 'Enter') { e.preventDefault(); open(results[active]); }
            }}
          />
          <button type="button" className="icon-btn" aria-label="Close search" onClick={onClose}><Icon name="close" size={16} /></button>
        </div>
        <div id="search-results" role="listbox" className="search-results">
          {results.length === 0 && <p className="set-desc">No results.</p>}
          {results.map((c, i) => (
            <button key={c.id} id={`search-${i}`} type="button" role="option" aria-selected={i === active} className="menu-item" data-active={i === active} onPointerMove={() => setActive(i)} onClick={() => open(c)}>
              <span className="grow ellipsis">{c.title}</span>
              <span className="sub ellipsis">{c.detail}</span>
            </button>
          ))}
        </div>
      </div>
    </div>
  );
}
