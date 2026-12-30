// Display formatting only. All numbers come from Rust; this never computes them.
import type { Cost, Trust } from '../data/source';

export function ago(iso: string, now = Date.now()): string {
  const t = Date.parse(iso);
  if (!Number.isFinite(t)) return '';
  const min = Math.max(0, Math.round((now - t) / 60000));
  if (min < 2) return 'now';
  if (min < 60) return `${min}m`;
  if (min < 24 * 60) return `${Math.round(min / 60)}h`;
  return `${Math.round(min / 1440)}d`;
}

/**
 * When a message was sent: "now" and minutes for the last hour, then the clock time, with
 * "Yesterday", the weekday within a week, the date, and the year once it is not this year.
 */
export function stamp(iso: string, now = new Date()): string {
  const t = new Date(iso);
  if (!Number.isFinite(t.getTime())) return '';
  const min = Math.max(0, Math.round((now.getTime() - t.getTime()) / 60000));
  if (min < 2) return 'now';
  if (min < 60) return `${min}m`;
  const time = t.toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' });
  const day = (d: Date) => new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime();
  const days = Math.round((day(now) - day(t)) / 86400000);
  if (days === 0) return time;
  if (days === 1) return `Yesterday ${time}`;
  if (days < 7) return `${t.toLocaleDateString([], { weekday: 'short' })} ${time}`;
  const date = t.toLocaleDateString([], t.getFullYear() === now.getFullYear() ? { month: 'short', day: 'numeric' } : { month: 'short', day: 'numeric', year: 'numeric' });
  return `${date}, ${time}`;
}

export function compact(n: number): string {
  if (n >= 1e9) return `${(n / 1e9).toFixed(1)}B`;
  if (n >= 1e6) return `${(n / 1e6).toFixed(1)}M`;
  if (n >= 1e3) return `${(n / 1e3).toFixed(1)}K`;
  return String(Math.round(n));
}

/** A byte count for people: "820 bytes", "1.4 MB", "2.1 GB" (1000-based, like file managers). */
export function bytes(n: number): string {
  if (!Number.isFinite(n) || n < 0) return 'unknown size';
  if (n < 1000) return `${Math.round(n)} ${Math.round(n) === 1 ? 'byte' : 'bytes'}`;
  const units = ['KB', 'MB', 'GB', 'TB'];
  let value = n / 1000;
  let unit = 0;
  while (value >= 1000 && unit < units.length - 1) { value /= 1000; unit += 1; }
  return `${value >= 100 ? Math.round(value) : value.toFixed(1)} ${units[unit]}`;
}

/** "$12.40", or "~$12.40" when the cost is an estimate (trust stays visible, quietly). */
export function money(usd: number, basis: Trust): string {
  const text = usd.toLocaleString('en-US', { style: 'currency', currency: 'USD', minimumFractionDigits: 2, maximumFractionDigits: 2 });
  return basis === 'exact' ? text : `~${text}`;
}

/** "~$1.20", "~$1.20*" when some of its usage has no known price (see `unpricedNote`), or "Cost not known" when none has. */
export function costTotal(cost: Cost): string {
  if (cost.costUsd == null) return 'Cost not known';
  return money(cost.costUsd, cost.basis) + (cost.unpriced ? '*' : '');
}

/** What the asterisk of `costTotal` stands for, shown on hover: "3 turns unpriced". */
export function unpricedNote({ costUsd, unpriced }: Cost): string | undefined {
  return costUsd != null && unpriced ? `${unpriced.toLocaleString('en-US')} ${unpriced === 1 ? 'turn' : 'turns'} unpriced` : undefined;
}

/** "Sat 09:00", "16:10" today, or "in 4d 17h" when further out. */
export function when(iso: string | null, now = new Date()): string {
  if (!iso) return '';
  const t = new Date(iso);
  if (Number.isNaN(t.getTime())) return '';
  const hm = t.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });
  if (t.toDateString() === now.toDateString()) return hm;
  const days = (t.getTime() - now.getTime()) / 86400000;
  if (days > 0 && days < 6) return `${t.toLocaleDateString([], { weekday: 'short' })} ${hm}`;
  const d = Math.floor(days);
  const h = Math.round((days - d) * 24);
  return days > 0 ? `in ${d}d ${h}h` : t.toLocaleDateString();
}

/** A limit meter's tone by the share used: yellow past half, orange past 85%, red once used up. */
export function usedTone(used: number | null): '' | 'warn' | 'high' | 'danger' {
  if (used == null) return '';
  if (used >= 100) return 'danger';
  if (used > 85) return 'high';
  if (used > 50) return 'warn';
  return '';
}

export function leftTone(pct: number | null): 'ok' | 'warn' | 'danger' | '' {
  if (pct == null) return '';
  if (pct < 10) return 'danger';
  if (pct < 30) return 'warn';
  return 'ok';
}

/** An error's message without trailing punctuation, so it can sit inside a sentence. */
export function reason(e: unknown, fallback: string): string {
  const text = (e instanceof Error ? e.message : '').trim().replace(/[.\s]+$/, '');
  return text || fallback;
}

const AGENT_NAMES: Record<string, string> = {
  'claude-code': 'Claude Code',
  codex: 'Codex',
  antigravity: 'Antigravity',
  opencode: 'OpenCode',
  'generic-cli': 'Command line agent',
  // Any agent that speaks the Agent Client Protocol; its own name is in its terminal and CLI profile.
  acp: 'ACP agent',
};

/** Friendly agent name for a provider slug; unknown slugs are shown as-is. */
export function agentName(slug: string): string {
  return AGENT_NAMES[slug] ?? slug;
}

/** Short model label for the compact composer chip (the agent logo sits beside it). */
export function shortModelName(name: string | null | undefined): string {
  const raw = (name ?? '').trim();
  if (!raw) return '';
  const withoutBrand = /^claude\s+(?!code\b)/i.test(raw) ? raw.replace(/^claude\s+/i, '') : raw;
  return withoutBrand.replace(/-\d{8}$/, '');
}

// Claude model names. The Claude CLI lists its models by alias ("Opus", "Sonnet") without a
// version, while a chat records the full ID it ran on (`claude-opus-5-5`). Noyce remembers the
// version each family last ran on here, so the menu can say "Opus 5.5" and mean what runs.
const CLAUDE_ID = /^claude-([a-z]+)-(\d+)(?:-(\d{1,2}))?(?:-\d{8})?(\[1m\])?$/i;
const CLAUDE_VERSIONS_KEY = 'noyce.claude.model-versions';

const title = (word: string) => word.charAt(0).toUpperCase() + word.slice(1).toLowerCase();

/** `claude-opus-5-5` -> "Opus 5.5", `claude-sonnet-5[1m]` -> "Sonnet 5 (1M context)"; '' for anything else. */
export function claudeModelName(id: string | null | undefined): string {
  const m = CLAUDE_ID.exec((id ?? '').trim());
  if (!m) return '';
  return `${title(m[1])} ${m[2]}${m[3] ? `.${m[3]}` : ''}${m[4] ? ' (1M context)' : ''}`;
}

function claudeVersions(): Record<string, string> {
  try {
    const raw = JSON.parse(localStorage.getItem(CLAUDE_VERSIONS_KEY) || '{}') as unknown;
    return raw && typeof raw === 'object' ? raw as Record<string, string> : {};
  } catch { return {}; }
}

/** Notes the version a Claude family ran on, from a full model ID a chat reported. */
export function rememberClaudeModel(id: string | null | undefined): void {
  const m = CLAUDE_ID.exec((id ?? '').trim());
  if (!m) return;
  const versions = claudeVersions();
  const version = `${m[2]}${m[3] ? `.${m[3]}` : ''}`;
  if (versions[m[1].toLowerCase()] === version) return;
  try { localStorage.setItem(CLAUDE_VERSIONS_KEY, JSON.stringify({ ...versions, [m[1].toLowerCase()]: version })); } catch { /* private mode: names stay as listed */ }
}

/** The alias a full ID runs under: `claude-opus-5-5` -> `opus`, with `[1m]` kept. */
export function claudeAliasOf(id: string | null | undefined): string {
  const m = CLAUDE_ID.exec((id ?? '').trim());
  return m ? `${m[1].toLowerCase()}${m[4] ? '[1m]' : ''}` : '';
}

/** A Claude alias's name with the version it last ran on: "Opus (1M context)" -> "Opus 5.5 (1M context)". */
export function claudeAliasLabel(alias: string, name: string): string {
  if (/\d/.test(name.replace(/\(1M context\)/i, ''))) return name;
  const family = alias.replace(/\[1m\]$/i, '').toLowerCase();
  const version = claudeVersions()[family];
  if (!version) return name;
  const [first, ...rest] = name.split(' ');
  return first.toLowerCase() === family ? [first, version, ...rest].join(' ') : name;
}
