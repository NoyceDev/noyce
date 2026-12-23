// One icon set: 24px grid, 1.6 stroke, round joins. Never emoji or text glyphs.
const PATHS: Record<string, string> = {
  plus: 'M12 5v14M5 12h14',
  compact: 'M4 3v5h5M20 3v5h-5M4 21v-5h5M20 21v-5h-5M4 8l5-5M20 8l-5-5M4 16l5 5M20 16l-5 5',
  effort: 'M4 18h3v-4H4zM10.5 18h3v-8h-3zM17 18h3V6h-3z',
  shield: 'M12 3l7 3v6c0 4.2-3 7.6-7 9-4-1.4-7-4.8-7-9V6z',
  minus: 'M5 12h14',
  area: 'M4 8V4h4M12 4h.01M16 4h4v4M20 12v.01M20 16v4h-4M12 20h.01M8 20H4v-4M4 12v.01',
  download: 'M12 4v11M7.5 11l4.5 4.5 4.5-4.5M5 20h14',
  export: 'M12 15V4M7.5 8.5 12 4l4.5 4.5M5 13v7h14v-7',
  sidebar: 'M3 4h18v16H3zM9 4v16',
  'overview-left': 'M3 4h18v16H3zM9 4v16',
  'overview-right': 'M3 4h18v16H3zM15 4v16',
  'overview-top': 'M3 4h18v16H3zM3 10h18',
  'overview-bottom': 'M3 4h18v16H3zM3 14h18',
  layout: 'M4 4h16v16H4zM12 4v16M4 12h16',
  grip: 'M9 6h.01M9 12h.01M9 18h.01M15 6h.01M15 12h.01M15 18h.01',
  reply: 'M9 6L4 11l5 5M4 11h9a7 7 0 0 1 7 7',
  back: 'M19 12H5M11 6l-6 6 6 6',
  forward: 'M5 12h14M13 6l6 6-6 6',
  graph: 'M3 6a2 2 0 1 0 4 0 2 2 0 0 0-4 0zM17 12a2 2 0 1 0 4 0 2 2 0 0 0-4 0zM3 18a2 2 0 1 0 4 0 2 2 0 0 0-4 0zM7 6.5c5 0 5 5.5 10 5.5M7 17.5c5 0 5-5.5 10-5.5',
  search: 'M11 5a6 6 0 1 0 0 12 6 6 0 0 0 0-12zM20 20l-4.5-4.5',
  insights: 'M4 19V9M10 19V5M16 19v-7M22 19H2',
  clock: 'M12 4a8 8 0 1 0 0 16 8 8 0 0 0 0-16zM12 8v4l3 2',
  user: 'M12 12a4 4 0 1 0 0-8 4 4 0 0 0 0 8zM4 21a8 8 0 0 1 16 0',
  mic: 'M12 3a3 3 0 0 0-3 3v6a3 3 0 0 0 6 0V6a3 3 0 0 0-3-3zM5 11a7 7 0 0 0 14 0M12 18v3',
  settings: 'M18.88 9.87 L21.46 10.38 L21.46 13.62 L18.88 14.13 L18.37 15.36 L19.84 17.54 L17.54 19.84 L15.36 18.37 L14.13 18.88 L13.62 21.46 L10.38 21.46 L9.87 18.88 L8.64 18.37 L6.46 19.84 L4.16 17.54 L5.63 15.36 L5.12 14.13 L2.54 13.62 L2.54 10.38 L5.12 9.87 L5.63 8.64 L4.16 6.46 L6.46 4.16 L8.64 5.63 L9.87 5.12 L10.38 2.54 L13.62 2.54 L14.13 5.12 L15.36 5.63 L17.54 4.16 L19.84 6.46 L18.37 8.64zM12 9a3 3 0 1 0 0 6 3 3 0 0 0 0-6z',
  folder: 'M3 7h6l2 2h10v9a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1z',
  filter: 'M4 6h16M7 12h10M10 18h4',
  chevronDown: 'M6 9l6 6 6-6',
  chevronUp: 'M6 15l6-6 6 6',
  chevronRight: 'M9 6l6 6-6 6',
  chevronLeft: 'M15 6l-6 6 6 6',
  send: 'M12 19V5M6 11l6-6 6 6',
  check: 'M5 12.5l4.5 4.5L19 7',
  eye: 'M2 12s3.6-7 10-7 10 7 10 7-3.6 7-10 7S2 12 2 12zM12 9a3 3 0 1 0 0 6 3 3 0 0 0 0-6z',
  eyeOff: 'M3 3l18 18M10.6 5.1A10.7 10.7 0 0 1 12 5c6.4 0 10 7 10 7a17.6 17.6 0 0 1-2.9 3.8M6.6 6.6C3.9 8.4 2 12 2 12s3.6 7 10 7a9.9 9.9 0 0 0 5.4-1.6M9.9 9.9a3 3 0 0 0 4.2 4.2',
  computer: 'M3 5h18v12H3zM8 21h8',
  phone: 'M7 3h10a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2zM11 18h2',
  home: 'M4 11l8-7 8 7v9H4z',
  chats: 'M4 5h16v11H9l-5 4z',
  quote: 'M10 7H5v5h4c0 2.5-1.5 4-4 4.5M19 7h-5v5h4c0 2.5-1.5 4-4 4.5',
  close: 'M6 6l12 12M18 6L6 18',
  copy: 'M8 8h12v12H8zM4 16V4h12',
  diff: 'M8 4v16M16 4v16M4 12h16',
  branch: 'M6 4v16M18 10a2 2 0 1 0 0-4 2 2 0 0 0 0 4zM6 20a2 2 0 1 0 0-4 2 2 0 0 0 0 4zM18 10c0 4-6 3-12 8',
  more: 'M12 5v.01M12 12v.01M12 19v.01',
  file: 'M6 3h8l4 4v14H6zM14 3v4h4',
  external: 'M14 4h6v6M20 4l-9 9M18 14v6H4V6h6',
  trash: 'M4 7h16M9 7V4h6v3M6 7l1 13h10l1-13',
  terminal: 'M4 5h16v14H4zM8 10l3 2-3 2M13 15h4',
  attach: 'M20 12l-8 8a5 5 0 01-7-7l9-9a3 3 0 014 4l-9 9a1 1 0 01-2-2l8-8',
  calendar: 'M4 6h16v14H4zM4 10h16M8 3v4M16 3v4',
  star: 'M12 3.5l2.6 5.4 5.9.8-4.3 4.1 1 5.9-5.2-2.8-5.2 2.8 1-5.9-4.3-4.1 5.9-.8z',
  reload: 'M20 12a8 8 0 1 1-2.5-5.8M20 4v5h-5',
  stop: 'M6 6l12 12M18 6L6 18',
  tools: 'M5 7h14M5 12h14M5 17h14',
  activity: 'M3 12h4l3-7 4 14 3-7h4',
  // A chip with its pins: what is running on a machine.
  running: 'M7 7h10v10H7zM10 10h4v4h-4zM10 3v4M14 3v4M10 17v4M14 17v4M3 10h4M3 14h4M17 10h4M17 14h4',
  mail: 'M3 5h18v14H3zM3 6.5l9 7 9-7',
  issue: 'M12 3l9 9-9 9-9-9zM12 8l4 4-4 4-4-4z',
  refresh: 'M20 12a8 8 0 1 1-2.3-5.6L20 9m0-5v5h-5',
  // Names the Overview rows already asked for but that had no path (they rendered blank).
  open: 'M3 5h18v14H3zM3 9h18M6.5 7h.01M9 7h.01',
  apps: 'M4 4h6v6H4zM14 4h6v6h-6zM4 14h6v6H4zM14 14h6v6h-6z',
  compare: 'M6 4a2 2 0 1 0 0 4 2 2 0 0 0 0-4zM18 16a2 2 0 1 0 0 4 2 2 0 0 0 0-4zM6 8v4a2 2 0 0 0 2 2h8a2 2 0 0 1 2 2',
  pointer: 'M5 3l13 6.5-5.5 1.8L10.7 17z M13 11.5l5 5',
  info: 'M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18zM12 11v6M12 7.5v.01',
  // Three actions, three icons: plan mode, report a problem, mark a message.
  plan: 'M4 6l1.5 1.5L8 5M4 12l1.5 1.5L8 11M4 18l1.5 1.5L8 17M12 6.5h8M12 12.5h8M12 18.5h8',
  bug: 'M8 10a4 4 0 0 1 8 0v5a4 4 0 0 1-8 0zM8 10h8M12 10v9M9.5 6.8L7.5 4M14.5 6.8l2-2.8M8 13H4M20 13h-4M8 10.5L5 8M16 10.5L19 8M8.3 16.5L5 19M15.7 16.5L19 19',
  bookmark: 'M7 4h10v16l-5-4-5 4z',
  // A pushpin: keeps a pane on one chat.
  pin: 'M9 3h6M10 3v6l-3 4h10l-3-4V3M12 13v8',
  'media-play': 'M8 5v14l11-7z',
  'media-pause': 'M8 5v14M16 5v14',
  'media-next': 'M6 6v12l9-6zM18 6v12',
  'media-previous': 'M18 6v12l-9-6zM6 6v12',
  shuffle: 'M4 7h3c4 0 6 10 10 10h3M4 17h3c1.6 0 2.8-1.6 3.9-3.5M13.1 9.5C14.2 7.6 15.4 7 17 7h3M17 4l3 3-3 3M17 14l3 3-3 3',
  repeat: 'M4 11V9a2 2 0 0 1 2-2h13M16 4l3 3-3 3M20 13v2a2 2 0 0 1-2 2H5M8 20l-3-3 3-3',
  music: 'M9 18V6l10-2v12M9 18a2 2 0 1 1-4 0 2 2 0 0 1 4 0zM19 16a2 2 0 1 1-4 0 2 2 0 0 1 4 0z',
  volume: 'M11 5L6 9H2v6h4l5 4V5zM15.5 8.5a5 5 0 0 1 0 7M18.5 6a9 9 0 0 1 0 12',
  cloud: 'M7 18.5h10.5a4 4 0 0 0 .6-7.95A6 6 0 0 0 6.6 9.1 4.7 4.7 0 0 0 7 18.5z',
  'cloud-off': 'M3 3l18 18M8.6 6.4A6 6 0 0 1 18.1 10.55a4 4 0 0 1 2.4 6.25M17.5 18.5H7a4.7 4.7 0 0 1-.4-9.4',
  sun: 'M12 8a4 4 0 1 0 0 8 4 4 0 0 0 0-8zM12 2.5v2M12 19.5v2M2.5 12h2M19.5 12h2M5.3 5.3l1.4 1.4M17.3 17.3l1.4 1.4M5.3 18.7l1.4-1.4M17.3 6.7l1.4-1.4',
  monitor: 'M4 5h16v11H4zM9 20h6M12 16v4',
  undo: 'M8.5 13.5L4 9l4.5-4.5M4 9h10a5.5 5.5 0 0 1 0 11h-3',
  moon: 'M20 14.5A8 8 0 0 1 9.5 4a8 8 0 1 0 10.5 10.5z',
  'send-now': 'M12 20V10M6.5 15.5 12 10l5.5 5.5M5 5h14',
  heart: 'M12 20.5l-1.4-1.3C5.4 14.4 2 11.3 2 7.5 2 4.4 4.4 2 7.5 2c1.7 0 3.4.8 4.5 2.1C13.1 2.8 14.8 2 16.5 2 19.6 2 22 4.4 22 7.5c0 3.8-3.4 6.9-8.6 11.7z',
  queue: 'M4 6h16M4 12h16M4 18h10M18 15v6M15 18h6',
  speaker: 'M6 3h12a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2zM12 10a4 4 0 1 0 0 8 4 4 0 0 0 0-8zM12 6.5h.01',
  globe: 'M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18zM3.5 9h17M3.5 15h17M12 3c-2.4 2.6-3.6 5.6-3.6 9s1.2 6.4 3.6 9M12 3c2.4 2.6 3.6 5.6 3.6 9s-1.2 6.4-3.6 9',
  camera: 'M4 8h3l2-3h6l2 3h3a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2v-8a2 2 0 0 1 2-2zM12 11a3.5 3.5 0 1 0 0 7 3.5 3.5 0 0 0 0-7z',
  rotate: 'M4 12a8 8 0 0 1 13.7-5.7L20 8.5M20 4v4.5h-4.5M20 12a8 8 0 0 1-13.7 5.7L4 15.5',
  recents: 'M7 5h10v14H7zM4 8v8M20 8v8',
  layers: 'M12 3l9 4.5-9 4.5-9-4.5zM3 12l9 4.5 9-4.5M3 16.5l9 4.5 9-4.5',
  package: 'M12 3l8 4.5v9L12 21l-8-4.5v-9zM12 12l8-4.5M12 12v9M12 12L4 7.5',
  'wifi-off': 'M2 2l20 20M8.5 16.5a5 5 0 0 1 7 0M5 13a10 10 0 0 1 5.2-2.6M14.3 10.4A10 10 0 0 1 19 13M2 9a15 15 0 0 1 4.4-2.8M10.7 5A15 15 0 0 1 22 9M12 20h.01',
  'alert-triangle': 'M10.3 3.9 1.8 18a2 2 0 0 0 1.7 3h17a2 2 0 0 0 1.7-3L13.7 3.9a2 2 0 0 0-3.4 0zM12 9v4M12 17h.01',
  lock: 'M7 11V7a5 5 0 0 1 10 0v4M5 11h14v10H5z',
  server: 'M3 4h18v7H3zM3 13h18v7H3zM7 7.5h.01M7 16.5h.01',
};

export function Icon({ name, size = 16 }: { name: keyof typeof PATHS | string; size?: number }) {
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <path d={PATHS[name] || ''} />
    </svg>
  );
}

// The Noyce mark (web/public/noyce-mark.svg): an N drawn as three parallel lanes. Below 40 px the lanes
// blur, so small sizes use the solid cut (web/public/noyce-mark-small.svg).
const MARK_LANES = [
  'M32.13 220 V85 A39 39 0 0 1 104.91 65.5 L170.58 179.25 A16.5 16.5 0 0 0 201.37 171 V36 H188.87 V171 A4 4 0 0 1 181.4 173 L115.73 59.25 A51.5 51.5 0 0 0 19.63 85 V220 Z',
  'M49.63 220 V85 A21.5 21.5 0 0 1 89.75 74.25 L155.42 188 A34 34 0 0 0 218.87 171 V36 H206.37 V171 A21.5 21.5 0 0 1 166.25 181.75 L100.58 68 A34 34 0 0 0 37.13 85 V220 Z',
  'M67.13 220 V85 A4 4 0 0 1 74.6 83 L140.27 196.75 A51.5 51.5 0 0 0 236.37 171 V36 H223.87 V171 A39 39 0 0 1 151.09 190.5 L85.42 76.75 A16.5 16.5 0 0 0 54.63 85 V220 Z',
];
const MARK_SOLID = 'M67.13 220 V85 A4 4 0 0 1 74.6 83 L140.27 196.75 A51.5 51.5 0 0 0 236.37 171 V36 H188.87 V171 A4 4 0 0 1 181.4 173 L115.73 59.25 A51.5 51.5 0 0 0 19.63 85 V220 Z';
const LANE_FILLS = ['var(--brand-lane-deep)', 'var(--brand-mark)', 'var(--brand-lane-light)'];

export function Mark({ size = 22, muted = false }: { size?: number; muted?: boolean }) {
  return (
    <svg width={size} height={size} viewBox="0 0 256 256" role="img" aria-label="Noyce">
      {size < 40
        ? <path fill={muted ? 'var(--line-strong)' : 'var(--brand-mark)'} d={MARK_SOLID} />
        : MARK_LANES.map((d, i) => <path key={i} fill={muted ? 'var(--line-strong)' : LANE_FILLS[i]} d={d} />)}
    </svg>
  );
}
