// Display formatting only. All numbers come from Rust; this never computes them.
import type { Trust } from '../data/source';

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
