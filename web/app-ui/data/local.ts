// LocalSource: reads the desktop daemon's API on this computer (Electron and the local console).
import type { Agent, Chat, ChatState, LimitWindow, ProviderLimits, Source, Today, Trust } from './source';

function token(): string {
  try {
    return new URLSearchParams(window.location.search).get('token') || '';
  } catch {
    return '';
  }
}

async function get<T>(path: string): Promise<T> {
  const response = await fetch(path, {
    headers: token() ? { Authorization: `Bearer ${token()}` } : {},
    signal: AbortSignal.timeout(15000),
  });
  if (!response.ok) throw new Error(`Request failed (${response.status})`);
  return (await response.json()) as T;
}

type RawSession = {
  id: string;
  agent?: string;
  title?: string | null;
  model?: string | null;
  project_name?: string;
  home_group?: string | null;
  live?: { state?: string };
  last_event_at?: string;
  total_cost_usd?: number;
  cost_basis?: string;
  subagents?: RawSession[];
  parent_session_id?: string | null;
};

type RawWindow = {
  label?: string;
  window_label?: string;
  remaining_pct?: number | null;
  resets_at?: string | null;
  basis?: string;
  stale?: boolean;
  reset_passed?: boolean;
  pace?: { runs_out_at?: string | null; stale?: boolean } | null;
};

type RawProvider = {
  provider: string;
  display_name: string;
  plan: string | null;
  windows: RawWindow[];
  headline_window: number | null;
  enable_hint: string | null;
};

function state(raw: RawSession): ChatState {
  if (raw.live?.state === 'waiting_for_you' || raw.home_group === 'needs_you') return 'waiting';
  if (raw.live?.state === 'working') return 'running';
  return 'idle';
}

function chat(raw: RawSession): Chat {
  return {
    id: raw.id,
    title: raw.title?.trim() || 'Untitled chat',
    agent: (raw.agent || 'unknown') as Agent,
    model: raw.model || undefined,
    project: raw.project_name || 'No project',
    state: state(raw),
    lastAt: raw.last_event_at || '',
    subagents: (raw.subagents || []).map(chat),
    costUsd: raw.total_cost_usd,
    costBasis: (raw.cost_basis || 'unknown') as Trust,
  };
}

function window_(raw: RawWindow): LimitWindow {
  return {
    label: raw.window_label || raw.label || 'Limit',
    // An assumed reset is not a fresh reading: show it as unknown rather than 100%.
    leftPct: raw.reset_passed ? null : raw.remaining_pct ?? null,
    resetsAt: raw.resets_at ?? null,
    runsOutAt: raw.pace && !raw.pace.stale ? raw.pace.runs_out_at ?? null : null,
    basis: (raw.basis || 'unknown') as Trust,
    stale: Boolean(raw.stale),
  };
}

export class LocalSource implements Source {
  readonly kind = 'local' as const;

  async chats(): Promise<Chat[]> {
    const data = await get<{ sessions?: RawSession[] }>('/api/v1/sessions?page=1&limit=200');
    // Subagents are listed under their parent chat, never as chats of their own.
    return (data.sessions || []).filter((s) => !s.parent_session_id).map(chat);
  }

  async limits(): Promise<ProviderLimits[]> {
    const data = await get<RawProvider[]>('/api/v1/providers/overview');
    return data.map((p) => {
      const windows = p.windows.map(window_);
      return {
        provider: p.provider,
        name: p.display_name,
        plan: p.plan,
        windows,
        headline: p.headline_window == null ? null : windows[p.headline_window] ?? null,
        note: windows.length ? null : p.enable_hint ? 'Limits are off' : 'No reading yet',
      };
    });
  }

  async today(): Promise<Today> {
    const data = await get<{ timeline?: { total_tokens?: number; total_cost_usd?: number; cost_basis?: string } }>('/api/v1/report?range=today');
    return {
      tokens: data.timeline?.total_tokens ?? 0,
      costUsd: data.timeline?.total_cost_usd ?? 0,
      basis: (data.timeline?.cost_basis || 'estimated') as Trust,
    };
  }

  async userName(): Promise<string | null> {
    const data = await get<{ display_name?: string }>('/api/v1/user').catch(() => null);
    const name = data?.display_name?.trim();
    // The daemon's placeholder is not a real name.
    return name && name !== 'Local Developer' ? name.split(' ')[0] : null;
  }
}
