// Local-only Remote timing metrics for Settings > About (P6). Never leaves the device.

export interface RequestTypeStats {
  type: string;
  count: number;
  p50Ms: number;
  p95Ms: number;
}

export interface RemoteTimingSummary {
  firstPaintMs: number | null;
  socketOpenMs: number | null;
  readyMs: number | null;
  firstDataMs: number | null;
  byType: RequestTypeStats[];
}

function percentile(sorted: number[], p: number): number {
  if (!sorted.length) return 0;
  const idx = Math.min(sorted.length - 1, Math.max(0, Math.ceil((p / 100) * sorted.length) - 1));
  return Math.round(sorted[idx]);
}

export class RemoteTiming {
  private readonly now: () => number;
  private readonly maxPerType: number;
  private bootMs: number;
  private firstPaintMs: number | null = null;
  private socketOpenMs: number | null = null;
  private readyMs: number | null = null;
  private firstDataMs: number | null = null;
  private samples = new Map<string, number[]>();

  constructor(now: () => number = () => (typeof performance !== 'undefined' ? performance.now() : Date.now()), maxPerType = 100) {
    this.now = now;
    this.maxPerType = maxPerType;
    this.bootMs = now();
  }

  private elapsed(): number {
    return Math.max(0, Math.round(this.now() - this.bootMs));
  }

  markFirstPaint() {
    if (this.firstPaintMs === null) this.firstPaintMs = this.elapsed();
  }

  markSocketOpen() {
    if (this.socketOpenMs === null) this.socketOpenMs = this.elapsed();
  }

  markReady() {
    if (this.readyMs === null) this.readyMs = this.elapsed();
  }

  markFirstData() {
    if (this.firstDataMs === null) this.firstDataMs = this.elapsed();
  }

  recordRequest(type: string, durationMs: number) {
    if (!type || !Number.isFinite(durationMs)) return;
    const list = this.samples.get(type) ?? [];
    list.push(Math.max(0, Math.round(durationMs)));
    if (list.length > this.maxPerType) list.splice(0, list.length - this.maxPerType);
    this.samples.set(type, list);
  }

  summary(): RemoteTimingSummary {
    const byType: RequestTypeStats[] = [];
    for (const [type, raw] of this.samples) {
      if (!raw.length) continue;
      const sorted = [...raw].sort((a, b) => a - b);
      byType.push({
        type,
        count: sorted.length,
        p50Ms: percentile(sorted, 50),
        p95Ms: percentile(sorted, 95),
      });
    }
    byType.sort((a, b) => b.count - a.count || a.type.localeCompare(b.type));
    return {
      firstPaintMs: this.firstPaintMs,
      socketOpenMs: this.socketOpenMs,
      readyMs: this.readyMs,
      firstDataMs: this.firstDataMs,
      byType,
    };
  }
}

export const remoteTiming = new RemoteTiming();
if (typeof window !== 'undefined' && typeof window.requestAnimationFrame === 'function') {
  window.requestAnimationFrame(() => remoteTiming.markFirstPaint());
}
