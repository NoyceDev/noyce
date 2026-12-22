// The strip along the bottom of the desktop window: how much of each agent's limit is used (the bar
// fills as it is used, and the number says the same), which
// computer this is, and the other machines agents can run on.
import { useEffect, useRef, useState, type ReactNode } from 'react';
import type { ProviderLimits, Source } from '../data/source';
import { AgentMark } from '../ui/AgentMark';
import { Icon } from '../ui/Icon';
import { ago, usedTone } from '../ui/format';
import { condenseUsage, leftWithWindow, windowTipLabel } from '../ui/status-usage';
import type { SpotifyController } from '../ui/useSpotify';
import { MediaPlayer } from './MediaPlayer';
import { usePref } from '../ui/prefs';
import { usePopoverFocus } from '../ui/popover-focus';
import { originName } from '../data/limits-origin';
import { loadTargets, targetLabel, type SshCheck } from './RemoteSession';

/** `reachable` is set for SSH hosts: true or false from the last Test, null when never tested. */
interface Host { key: string; label: string; detail: string; reachable?: boolean | null; checkedAt?: string }

/** One letter for the limit window the bar shows: S for the short session window, W for weekly. */
export function windowLetter(label: string): { letter: string; name: string } {
  const l = label.toLowerCase();
  if (/week|7.?d|seven/.test(l)) return { letter: 'W', name: 'Weekly' };
  if (/session|hour|5h|5-h/.test(l)) return { letter: 'S', name: 'Session' };
  if (/month/.test(l)) return { letter: 'M', name: 'Monthly' };
  if (/day|daily/.test(l)) return { letter: 'D', name: 'Daily' };
  return { letter: (label.trim()[0] || '?').toUpperCase(), name: label };
}

function usedOf(leftPct: number | null): number | null {
  return leftPct == null ? null : Math.max(0, Math.min(100, Math.round(100 - leftPct)));
}

function resetText(iso: string | null): string {
  if (!iso) return '';
  const at = new Date(iso);
  if (Number.isNaN(at.getTime())) return '';
  const sameDay = at.toDateString() === new Date().toDateString();
  return ` Resets ${sameDay ? '' : at.toLocaleDateString([], { weekday: 'short' }) + ' '}${at.toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' })}.`;
}

/** `origin` is where the open chat runs (`wsl:<distro>`, `ssh:<address>`); empty for this computer or no chat. */
export function StatusBar({ source, spotify, limits, origin, onOpenInsights, onReport, extra }: { source: Source; origin?: string; spotify: SpotifyController; limits: ProviderLimits[] | null; onOpenInsights: () => void; onReport?: () => void; extra?: ReactNode }) {
  const [name, setName] = useState<string | null>(null);
  const [hosts, setHosts] = useState<Host[] | null>(null);
  const [open, setOpen] = useState(false);
  const box = useRef<HTMLDivElement>(null);
  const [mediaPref] = usePref('media-controls', true);
  // Media controls are desktop only: a phone or browser over Remote never sees or drives the desktop's playback.
  const mediaOn = mediaPref && source.kind !== 'account';

  useEffect(() => {
    if (!source.desktop) return;
    source.desktop.get<{ name?: string }>('host').then((r) => setName(r.name || null)).catch(() => setName(null));
  }, [source]);

  // This computer, its WSL distributions and saved SSH targets: every place an agent can run.
  const loadHosts = () => {
    const local: Host = { key: 'local', label: name || 'This computer', detail: 'This computer' };
    Promise.all([
      source.command({ type: 'wsl_distros' }, 'wsl_distros', 10000).then((r) => (r.distros as { name: string; label: string }[]) || []).catch(() => []),
      loadTargets(source).catch(() => ({ targets: [], checks: {} as Record<string, SshCheck> })),
    ]).then(([distros, ssh]) => setHosts([
      local,
      ...distros.map((d) => ({ key: `wsl:${d.name}`, label: d.label || d.name, detail: 'WSL on this computer' })),
      ...ssh.targets.map((t) => {
        const check = ssh.checks[t.id];
        return {
          key: `ssh:${t.id}`,
          label: targetLabel(t),
          detail: !check ? 'SSH, not tested' : check.reachable ? 'SSH, reachable' : 'SSH, unreachable',
          reachable: check ? check.reachable : null,
          checkedAt: check?.checked_at,
        };
      }),
    ]));
  };
  useEffect(() => { if (source.desktop) loadHosts(); /* eslint-disable-next-line react-hooks/exhaustive-deps */ }, [source, name]);

  useEffect(() => {
    if (!open) return;
    const close = (e: Event) => {
      if (e instanceof KeyboardEvent ? e.key === 'Escape' : !box.current?.contains(e.target as Node)) setOpen(false);
    };
    window.addEventListener('pointerdown', close); window.addEventListener('keydown', close);
    return () => { window.removeEventListener('pointerdown', close); window.removeEventListener('keydown', close); };
  }, [open]);
  usePopoverFocus(open, () => box.current?.querySelector<HTMLElement>('.status-host-menu'));

  // Every account with limits (or an expired/auth-required alert) gets a chip, like Insights:
  // an old reading shows dimmed, and a window with no current number shows a dash instead of hiding the account.
  const usage = (limits || []).filter((p) => p.headline || p.windows.length > 0 || Boolean(p.authState));
  if (!source.desktop && usage.length === 0 && !mediaOn && !extra) return null;
  const { shown, more } = condenseUsage(usage);

  return (
    <footer className="status-bar" aria-label="Status">
      {extra}
      <div className="status-usage">
        {shown.map((p) => {
          const who = `${p.name}${p.account ? ` (${p.account})` : ''}`;
          const tipId = `status-tip-${p.provider}-${p.account ?? ''}`.replace(/[^a-zA-Z0-9_-]/g, '-');
          if (p.authState || (!p.headline && p.windows.length === 0)) {
            const authText = p.authState === 'auth_required' ? 'Auth' : 'Expired';
            const authHeading = p.authState === 'auth_required' ? 'Sign in required' : 'Subscription or sign-in expired';
            const label = `${who}: ${p.sourceIssue || authHeading}. Open Insights for details.`;
            return (
              <span key={`${p.provider}:${p.account ?? ''}`} className="status-agent-wrap">
                <button type="button" className="status-agent warn" aria-label={label} aria-describedby={tipId} onClick={onOpenInsights}>
                  <AgentMark agent={p.provider} name={p.name} />
                  <span className="status-meter" aria-hidden="true"><span style={{ width: '0%' }} /></span>
                  <span className="status-pct" aria-hidden="true">{authText}</span>
                </button>
                <span className="status-tip" role="tooltip" id={tipId}>
                  <strong>{p.name}{p.account ? ` (${p.account})` : ''}{p.plan ? <span className="sub"> · {p.plan}</span> : null}</strong>
                  <span className="status-tip-row"><span className="status-tip-name">{authHeading}</span></span>
                  {(p.sourceIssue || p.note) && <span className="status-tip-sub">{p.sourceIssue || p.note}</span>}
                  <span className="status-tip-foot">Click for Insights.</span>
                </span>
              </span>
            );
          }
          const head = p.headline ?? p.windows[0];
          const used = usedOf(head.leftPct);
          const win = windowLetter(head.label);
          const state = used == null
            ? `no current reading for the ${win.name.toLowerCase()} limit.${resetText(head.resetsAt)}`
            : `${used}% of the ${win.name.toLowerCase()} limit used.${resetText(head.resetsAt)}${head.stale ? ' This number may be out of date.' : ''}`;
          const label = `${who}: ${state} Open Insights for details.`;
          return (
            <span key={`${p.provider}:${p.account ?? ''}`} className="status-agent-wrap">
              <button type="button" className={`status-agent ${used == null ? '' : usedTone(used)}${used == null || head.stale ? ' stale' : ''}`} aria-label={label} aria-describedby={tipId} onClick={onOpenInsights}>
                <AgentMark agent={p.provider} name={p.name} />
                <span className="status-meter" aria-hidden="true"><span style={{ width: `${used ?? 0}%` }} /></span>
                <span className="status-pct" aria-hidden="true">{used == null ? '–' : `${used}%`}</span>
                <span className="status-win" aria-hidden="true">{win.letter}</span>
              </button>
              <span className="status-tip" role="tooltip" id={tipId}>
                <strong>{p.name}{p.account ? ` (${p.account})` : ''}{p.plan ? <span className="sub"> · {p.plan}</span> : null}</strong>
                {(p.windows.length ? p.windows : [head]).map((w) => {
                  const u = usedOf(w.leftPct);
                  const wn = windowLetter(w.label);
                  return (
                    <span key={w.label} className={`status-tip-row ${w === head ? 'shown' : ''}`}>
                      <span className="status-tip-name">{windowTipLabel(wn.name, w.label)}</span>
                      <span className="status-tip-val">{u == null ? 'No reading' : `${u}% used`}</span>
                      {(w.resetsAt || w.stale) && <span className="status-tip-sub">{resetText(w.resetsAt).trim()}{w.stale ? ' May be out of date.' : ''}</span>}
                    </span>
                  );
                })}
                <span className="status-tip-foot">The bar shows the {win.name.toLowerCase()} limit. Click for Insights.</span>
              </span>
            </span>
          );
        })}
        {more > 0 && (
          <button type="button" className="status-more" aria-label={`${more} more ${more === 1 ? 'account' : 'accounts'} with limits. Open Insights for the full list.`} onClick={onOpenInsights}>+{more}</button>
        )}
      </div>
      {mediaOn && <MediaPlayer source={source} spotify={spotify} />}
      {source.desktop && (
        <div className="status-hosts" ref={box}>
          {onReport && (
            <span className="status-agent-wrap status-report">
              <button type="button" className="status-icon-btn" aria-label="Report a problem" aria-describedby="status-report-tip" onClick={onReport}><Icon name="flag" size={15} /></button>
              <span className="status-tip" role="tooltip" id="status-report-tip">Report a problem</span>
            </span>
          )}
          {origin ? <span className="status-name" title={`This chat runs on ${originName(origin)}`}>{originName(origin)}</span>
            : name && <span className="status-name" title="This computer">{name}</span>}
          <button type="button" className="status-host-btn" aria-haspopup="dialog" aria-expanded={open} onClick={() => { if (!open) loadHosts(); setOpen(!open); }}>
            {hosts ? `${hosts.length} ${hosts.length === 1 ? 'host' : 'hosts'}` : 'Hosts'}
          </button>
          {open && (
            <div className="menu status-host-menu" role="dialog" aria-label="Where agents can run" tabIndex={-1}>
              <div className="label">Where agents can run</div>
              {(hosts || []).map((h) => (
                <div key={h.key} className="status-host-row" title={h.checkedAt ? `Last tested ${ago(h.checkedAt) === 'now' ? 'just now' : `${ago(h.checkedAt)} ago`}` : undefined}>
                  <Icon name={h.key === 'local' ? 'computer' : 'terminal'} size={16} />
                  <span className="grow ellipsis" title={h.label}>{h.label}</span>
                  {h.reachable !== undefined && <span className="remote-state" data-state={h.reachable === null ? 'unknown' : h.reachable ? 'connected' : 'disconnected'}><span className="remote-dot" aria-hidden="true" /></span>}
                  <span className="sub">{h.detail}</span>
                </div>
              ))}
              <p className="status-host-note">Choose one under Runs on in the folder chip above the message box. Add SSH machines and press Test in Settings, Machines.</p>
            </div>
          )}
        </div>
      )}
    </footer>
  );
}
