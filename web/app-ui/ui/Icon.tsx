// One icon set: 24px grid, 1.6 stroke, round joins. Never emoji or text glyphs.
const PATHS: Record<string, string> = {
  plus: 'M12 5v14M5 12h14',
  sidebar: 'M3 4h18v16H3zM9 4v16',
  panel: 'M3 4h18v16H3zM15 4v16',
  back: 'M19 12H5M11 6l-6 6 6 6',
  forward: 'M5 12h14M13 6l6 6-6 6',
  search: 'M11 5a6 6 0 1 0 0 12 6 6 0 0 0 0-12zM20 20l-4.5-4.5',
  insights: 'M4 19V9M10 19V5M16 19v-7M22 19H2',
  clock: 'M12 4a8 8 0 1 0 0 16 8 8 0 0 0 0-16zM12 8v4l3 2',
  settings: 'M12 9a3 3 0 1 0 0 6 3 3 0 0 0 0-6zM12 3v2M12 19v2M4.2 7.5l1.7 1M18.1 15.5l1.7 1M4.2 16.5l1.7-1M18.1 8.5l1.7-1',
  folder: 'M3 7h6l2 2h10v9a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1z',
  filter: 'M4 6h16M7 12h10M10 18h4',
  chevronDown: 'M6 9l6 6 6-6',
  chevronUp: 'M6 15l6-6 6 6',
  chevronRight: 'M9 6l6 6-6 6',
  send: 'M12 19V5M6 11l6-6 6 6',
  check: 'M5 12.5l4.5 4.5L19 7',
  computer: 'M3 5h18v12H3zM8 21h8',
  home: 'M4 11l8-7 8 7v9H4z',
  chats: 'M4 5h16v11H9l-5 4z',
  close: 'M6 6l12 12M18 6L6 18',
  copy: 'M8 8h12v12H8zM4 16V4h12',
  diff: 'M8 4v16M16 4v16M4 12h16',
  more: 'M12 5v.01M12 12v.01M12 19v.01',
  file: 'M6 3h8l4 4v14H6zM14 3v4h4',
  external: 'M14 4h6v6M20 4l-9 9M18 14v6H4V6h6',
  trash: 'M4 7h16M9 7V4h6v3M6 7l1 13h10l1-13',
  terminal: 'M4 5h16v14H4zM8 10l3 2-3 2M13 15h4',
  attach: 'M20 12l-8 8a5 5 0 01-7-7l9-9a3 3 0 014 4l-9 9a1 1 0 01-2-2l8-8',
  calendar: 'M4 6h16v14H4zM4 10h16M8 3v4M16 3v4',
};

export function Icon({ name, size = 16 }: { name: keyof typeof PATHS | string; size?: number }) {
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <path d={PATHS[name] || ''} />
    </svg>
  );
}

/** The Gnomcode mark (web/public/gnomcode-mark.svg): a triangle with a square set into it. */
export function Mark({ size = 22, muted = false }: { size?: number; muted?: boolean }) {
  const fill = muted ? 'var(--line-strong)' : '#4f67f0';
  return (
    <svg width={size} height={size} viewBox="0 0 2048 2048" role="img" aria-label="Gnomcode">
      <path fill={fill} d="M290.67 1756.53V291.47h1465.06z" />
      <path fill={fill} d="M799.39 789.88h957.95v957.95H799.39z" />
    </svg>
  );
}
