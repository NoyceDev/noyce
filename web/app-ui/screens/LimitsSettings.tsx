// Settings > Agents > Exact limits. One row per provider the desktop lists, all the same shape:
// the switch, when the last reading arrived, and why it stopped (with the step that fixes it).
// The list comes from the desktop, so a provider added there shows up here with no change.
import { useCallback, useEffect, useState } from 'react';
import type { DesktopApi } from '../data/source';
import { SkRows } from '../ui/Skeleton';
import { ago, reason } from '../ui/format';
import { placeLines, type LimitsPlace } from '../ui/setup-steps';
import { Group, Row, Switch } from './Settings';

export type LimitsSource = { id: string; name: string; enabled: boolean; last_refreshed: string | null; issue: string | null; fallback: string; places?: LimitsPlace[] };

export function limitsStatus(source: LimitsSource): { text: string; tone: string } {
  if (!source.enabled) return { text: 'Off', tone: '' };
  if (source.issue) return { text: 'Needs attention', tone: 'warn' };
  // Every place read idle: nothing to fix, it is just not signed in anywhere it was used.
  if (source.places?.length && source.places.every((p) => p.state === 'idle')) return { text: 'Not signed in', tone: '' };
  if (source.last_refreshed) return { text: `Refreshed ${ago(source.last_refreshed)}`, tone: 'ok' };
  return { text: 'Waiting for the first reading', tone: '' };
}

export function LimitsSettings({ api }: { api: DesktopApi }) {
  const [rows, setRows] = useState<LimitsSource[] | null>(null);
  const [error, setError] = useState('');
  const [busy, setBusy] = useState('');

  const load = useCallback(() => {
    api.get<{ providers: LimitsSource[] }>('limits').then((r) => setRows(r.providers)).catch((e: unknown) => {
      setError(`Could not load exact limits: ${reason(e, 'the desktop did not answer')}. Reopen Settings to try again.`);
    });
  }, [api]);
  useEffect(load, [load]);

  const toggle = async (id: string, on: boolean) => {
    setBusy(id); setError('');
    try {
      const r = await api.post<{ providers: LimitsSource[] }>(`limits/${id}`, { enabled: on });
      setRows(r.providers);
    } catch (e) {
      setError(`Could not change exact limits: ${reason(e, 'the desktop did not answer')}. Try again.`);
      load();
    } finally {
      setBusy('');
    }
  };

  return (
    <div data-testid="limits-section" style={{ display: 'contents' }}>
      <Group title="Exact limits">
        {error && <div className="set-row"><p className="error" role="alert">{error}</p></div>}
        {!rows ? <SkRows n={3} /> : rows.map((s) => {
          const status = limitsStatus(s);
          return (
            <Row
              key={s.id}
              title={s.name}
              desc={<>
                <span className="desc-line">Reads your {s.name} limits from the provider every minute with its own sign-in, even when no {s.name} agent is running, so an early reset shows up. Never a model request.</span>
                <span className="desc-line" data-testid={`limits-terms-${s.id}`}>Your {s.name} sign-in is used by Noyce, not by {s.name}&apos;s own app. The provider may not allow that, and it could affect your account. Without this, Noyce estimates your limits.</span>
                {s.enabled && placeLines(s.places).map((line) => <span key={line.text} className={`desc-line${line.tone === 'warn' ? ' warn' : ''}`}>{line.text}</span>)}
                {s.enabled && s.issue && !s.places?.length && <span className="desc-line" role="status" data-testid={`limits-issue-${s.id}`}>{s.issue}</span>}
              </>}
            >
              <span className={`status ${status.tone}`}>{status.text}</span>
              <Switch label={`Exact ${s.name} limits`} on={s.enabled} disabled={busy !== ''} onChange={(on) => void toggle(s.id, on)} />
            </Row>
          );
        })}
      </Group>
    </div>
  );
}
