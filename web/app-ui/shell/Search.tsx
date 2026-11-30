// Find a chat by title or project. Opens from the title bar search button or Ctrl/Cmd+K.
import { useEffect, useMemo, useRef, useState } from 'react';
import type { Chat } from '../data/source';
import { Icon } from '../ui/Icon';

export function Search({ chats, onOpen, onClose }: { chats: Chat[]; onOpen: (id: string) => void; onClose: () => void }) {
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
    return (q ? sorted.filter((c) => `${c.title} ${c.project}`.toLowerCase().includes(q)) : sorted).slice(0, 50);
  }, [chats, query]);

  useEffect(() => setActive(0), [query]);

  const open = (c: Chat | undefined) => { if (c) { onOpen(c.id); onClose(); } };

  return (
    <div className="modal-backdrop search-backdrop" onPointerDown={(e) => { if (e.target === e.currentTarget) onClose(); }}>
      <div className="modal search" role="dialog" aria-modal="true" aria-label="Search chats" onKeyDown={(e) => { if (e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); onClose(); } }}>
        <div className="search-field">
          <Icon name="search" size={16} />
          <input
            ref={input}
            value={query}
            placeholder="Search chats and projects"
            aria-label="Search chats and projects"
            aria-controls="search-results"
            aria-activedescendant={results[active] ? `search-${active}` : undefined}
            onChange={(e) => setQuery(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === 'ArrowDown') { e.preventDefault(); setActive((i) => Math.min(i + 1, results.length - 1)); }
              else if (e.key === 'ArrowUp') { e.preventDefault(); setActive((i) => Math.max(i - 1, 0)); }
              else if (e.key === 'Enter') { e.preventDefault(); open(results[active]); }
            }}
          />
          <button type="button" className="icon-btn" aria-label="Close search" onClick={onClose}><Icon name="close" size={16} /></button>
        </div>
        <div id="search-results" role="listbox" className="search-results">
          {results.length === 0 && <p className="set-desc">No chats match.</p>}
          {results.map((c, i) => (
            <button key={c.id} id={`search-${i}`} type="button" role="option" aria-selected={i === active} className="menu-item" data-active={i === active} onPointerMove={() => setActive(i)} onClick={() => open(c)}>
              <span className="grow ellipsis">{c.title}</span>
              <span className="sub ellipsis">{c.project}</span>
            </button>
          ))}
        </div>
      </div>
    </div>
  );
}
