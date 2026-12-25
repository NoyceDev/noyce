// Says that a new version is ready, wherever the person is in Noyce, and installs it with one
// press. "Later" hides it until the next version. The words come from describeUpdate (desktop)
// and from the Android app's own updater (mobile/www/shell-update.mjs).
import { useEffect, useState } from 'react';
import type { Source } from '../data/source';
import { describeShellUpdate, runShellUpdate, shellUpdate, type ShellUpdateStatus } from './shell-update';
import { DOWNLOADS_PAGE, describeUpdate, type UpdateStatus } from './update-status';

/** The Android app's own update state, which changes while it downloads and installs. */
export function useShellUpdate(): ShellUpdateStatus | null {
  const [status, setStatus] = useState<ShellUpdateStatus | null>(() => shellUpdate()?.status ?? null);
  useEffect(() => {
    const read = () => setStatus(shellUpdate()?.status ?? null);
    read();
    window.addEventListener('noyce-shell-update', read);
    return () => window.removeEventListener('noyce-shell-update', read);
  }, []);
  return status;
}

const LATER = 'noyce_update_later';

export function UpdateNotice({ source }: { source: Source }) {
  const shell = useShellUpdate();
  const [status, setStatus] = useState<UpdateStatus | null>(null);
  const [later, setLater] = useState(() => { try { return localStorage.getItem(LATER) || ''; } catch { return ''; } });
  const bridge = typeof window === 'undefined' ? undefined : (window as unknown as { noyceDesktop?: { restartToUpdate?: () => void } }).noyceDesktop;
  useEffect(() => {
    if (source.kind !== 'local' || !source.desktop) return undefined;
    let live = true;
    const read = () => {
      if (document.hidden) return;
      source.desktop!.get<UpdateStatus>('update/status').then((it) => { if (live) setStatus(it); }).catch(() => { /* About says when it cannot be read. */ });
    };
    read();
    const timer = window.setInterval(read, 60_000);
    document.addEventListener('visibilitychange', read);
    return () => { live = false; window.clearInterval(timer); document.removeEventListener('visibilitychange', read); };
  }, [source]);

  const onPhone = shell && ['ready', 'allow', 'installing'].includes(shell.state);
  const waiting = !onPhone && status && (status.state === 'ready' || (status.state === 'available' && status.held?.failed));
  const version = onPhone ? shell.next : waiting ? `${status.available_version}${status.held?.failed ? ' failed' : ''}` : '';
  if (!version || later === version) return null;
  const phone = onPhone ? describeShellUpdate(shell) : null;
  const desktop = waiting ? describeUpdate(status, Boolean(bridge?.restartToUpdate)) : null;
  const hide = () => {
    setLater(version);
    try { localStorage.setItem(LATER, version); } catch { /* it shows again next time */ }
  };
  return (
    <section className="onboard-card" aria-label="Noyce update" data-testid="update-notice">
      <div className="grow">
        <div className="set-desc" role="status">{phone ? phone.text : desktop!.text}</div>
        {phone?.error && <div className="set-desc error" role="alert">{phone.error}</div>}
      </div>
        {phone?.action && <button type="button" className="btn primary" onClick={() => runShellUpdate(phone.action!.run)}>{phone.action.label}</button>}
        {desktop?.action.kind === 'restart' && <button type="button" className="btn primary" onClick={() => bridge?.restartToUpdate?.()}>{desktop.action.label}</button>}
        {desktop?.action.kind === 'link' && <a className="btn primary" data-external href={desktop.action.href || DOWNLOADS_PAGE} target="_blank" rel="noopener noreferrer">Open downloads page</a>}
        {shell?.state !== 'installing' && <button type="button" className="btn outline" onClick={hide}>{status?.held?.failed ? 'OK' : 'Later'}</button>}
    </section>
  );
}
