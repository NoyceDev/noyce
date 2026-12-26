// Hands a content-free widget snapshot to the Android app's home-screen widgets (ADR 0066).
// Runs only inside the Capacitor shell; a no-op in browsers. Never passes titles or conversation text.

type Day = { date: string; level: number };
type Heatmap = { days?: Day[]; stats?: { total_tokens?: number; current_streak?: number } } | null | undefined;
type Quota = {
  provider: string;
  used_pct?: number | null;
  remaining_pct?: number | null;
  resets_at: string | null;
  basis: string;
  state?: string;
  expired?: boolean;
  source_issue?: string | null;
  pace?: { runs_out_at?: string | null; stale?: boolean } | null;
};
type Today = { total_tokens?: number; total_cost_usd?: number; cost_basis?: string; priced_turns?: number; unpriced_turns?: number } | null | undefined;
type Session = { agent?: string; project_name?: string; home_group?: string | null };

export type WidgetWaitingItem = {
  agent?: string;
  project?: string;
  host_name?: string;
  profile_name?: string;
  remaining_secs?: number;
};

export type WidgetMeta = {
  host_name?: string | null;
  /** Whose usage it is, when it is not that of `host_name` alone. */
  usage_of?: string | null;
  profile_name?: string | null;
  remote_enabled?: boolean | null;
  headless?: boolean | null;
  waiting?: WidgetWaitingItem[];
  enabled_agents?: string[];
  jake?: WidgetJake | null;
};

/** How Jake is, without what his work is called. */
export type WidgetJake = { mood: string; outfit: string; working: number; waiting: number; next_reminder: string | null };

type Bridge = { setSnapshot(options: { json: string }): Promise<void> };

function bridge(): Bridge | undefined {
  const cap = (globalThis as { Capacitor?: { isNativePlatform?: () => boolean; Plugins?: { WidgetBridge?: Bridge } } }).Capacitor;
  return cap?.isNativePlatform?.() ? cap.Plugins?.WidgetBridge : undefined;
}

function isQuotaExpired(q: Quota): boolean {
  return q.expired === true || q.state === 'expired';
}

function usedPctOf(q: Quota): number {
  if (typeof q.used_pct === 'number' && Number.isFinite(q.used_pct)) return q.used_pct;
  if (typeof q.remaining_pct === 'number' && Number.isFinite(q.remaining_pct)) {
    return Math.max(0, Math.min(100, 100 - q.remaining_pct));
  }
  return 0;
}

/** Builds the widget payload; exported for tests. */
export function widgetSnapshot(
  generatedAt: string,
  heatmap: Heatmap,
  quota: Quota[],
  sessions: Session[],
  today?: Today,
  meta?: WidgetMeta,
) {
  const enabledSet = Array.isArray(meta?.enabled_agents) ? new Set(meta.enabled_agents) : null;
  const headline = new Map<string, Quota>();
  for (const q of quota) {
    if (enabledSet && !enabledSet.has(q.provider)) continue;
    // No reading is not a full limit.
    if (!isQuotaExpired(q) && typeof q.used_pct !== 'number' && typeof q.remaining_pct !== 'number') continue;
    const seen = headline.get(q.provider);
    if (!seen) {
      headline.set(q.provider, q);
      continue;
    }
    const qExp = isQuotaExpired(q);
    const seenExp = isQuotaExpired(seen);
    if ((qExp && !seenExp) || (qExp === seenExp && usedPctOf(q) > usedPctOf(seen))) {
      headline.set(q.provider, q);
    }
  }

  const defaultHost = meta?.host_name || undefined;
  const defaultProfile = meta?.profile_name || undefined;
  const remoteBlocked = meta?.remote_enabled === false && !meta?.headless;
  const waiting = remoteBlocked
    ? []
    : Array.isArray(meta?.waiting)
      ? meta.waiting.slice(0, 5).map((item) => ({
          agent: item.agent || '',
          project: item.project || '',
          ...(item.host_name || defaultHost ? { host_name: item.host_name || defaultHost } : {}),
          ...(item.profile_name || defaultProfile ? { profile_name: item.profile_name || defaultProfile } : {}),
          ...(typeof item.remaining_secs === 'number' ? { remaining_secs: item.remaining_secs } : {}),
        }))
      : sessions
          .filter((s) => s.home_group === 'needs_you')
          .slice(0, 5)
          .map((s) => ({
            agent: s.agent || '',
            project: s.project_name || '',
            ...(defaultHost ? { host_name: defaultHost } : {}),
            ...(defaultProfile ? { profile_name: defaultProfile } : {}),
          }));

  return {
    generated_at: generatedAt,
    host_name: meta?.host_name || null,
    usage_of: meta?.usage_of || null,
    profile_name: meta?.profile_name || null,
    remote_enabled: meta?.remote_enabled ?? true,
    headless: Boolean(meta?.headless),
    // A cost with no known price is null, never zero; basis `unknown` means some usage is unpriced.
    today: today
      ? {
          tokens: today.total_tokens ?? 0,
          cost_usd: (today.unpriced_turns ?? 0) > 0 && !today.priced_turns ? null : today.total_cost_usd ?? null,
          basis: today.cost_basis || 'estimated',
        }
      : null,
    heatmap: heatmap
      ? {
          days: (heatmap.days || []).slice(-40 * 7).map((d) => ({ date: d.date, level: d.level })),
          stats: { total_tokens: heatmap.stats?.total_tokens ?? 0, current_streak: heatmap.stats?.current_streak ?? 0 },
        }
      : null,
    limits: [...headline.values()].map((q) => {
      if (isQuotaExpired(q)) {
        return {
          provider: q.provider,
          used_pct: null,
          expired: true,
          state: 'expired',
          resets_at: null,
          basis: q.basis,
          runs_out_at: null,
        };
      }
      return {
        provider: q.provider,
        used_pct: usedPctOf(q),
        expired: false,
        state: q.state || 'ok',
        resets_at: q.resets_at,
        basis: q.basis,
        runs_out_at: q.pace && !q.pace.stale ? q.pace.runs_out_at ?? null : null,
      };
    }),
    waiting,
    jake: meta?.jake ?? null,
  };
}

const SENT_KEY = 'noyce-widgets-at';

/** Whether there are widgets to fill: only in the Android app. */
export const hasWidgets = (): boolean => bridge() !== undefined;

/** Sends the snapshot to the widgets when running in the Android app. Fails silently. */
export function publishWidgetSnapshot(
  generatedAt: string | null | undefined,
  heatmap: Heatmap,
  quota: Quota[],
  sessions: Session[],
  today?: Today,
  meta?: WidgetMeta,
  /** Straight from the computer, not the account's copy. */
  live = false,
): void {
  const target = bridge();
  if (!target || !generatedAt) return;
  try {
    // The account's copy can be older than what the computer itself said last.
    if (!live && Date.parse(localStorage.getItem(SENT_KEY) ?? '') > Date.parse(generatedAt)) return;
    localStorage.setItem(SENT_KEY, generatedAt);
  } catch { /* storage unavailable */ }
  target.setSnapshot({ json: JSON.stringify(widgetSnapshot(generatedAt, heatmap, quota, sessions, today, meta)) }).catch(() => undefined);
}

/** After signing out the widgets show nothing of the account. */
export function clearWidgets(): void {
  try { localStorage.removeItem(SENT_KEY); } catch { /* storage unavailable */ }
  bridge()?.setSnapshot({ json: 'null' }).catch(() => undefined);
}
