import { Icon } from '../ui/Icon';
import { EmptyState, ListRow } from '../ui/Primitives';
import { useCallback, useEffect, useState } from 'react';
import { supabase } from '../../lib/supabase';
import { savedDevice } from '../../lib/remote-device';
import { Confirm } from '../ui/Confirm';
import { ago } from '../ui/format';
import { LoadingState, SkSettings } from '../ui/Skeleton';
import { Group, Row } from './Settings';
import { LostDevice } from './LostDevice';
import { useDataChanged } from '../data/changes';
import { useKept } from '../data/kept';
import type { Source } from '../data/source';

// Matches the window the desktop picker uses to call a desktop online.
const ONLINE_MS = 3 * 60 * 1000;

type Desktop = { id: string; name: string; last_seen_at: string };
type Device = { id: string; desktop_id: string; name: string; created_at: string };
type Directory = { owner: string; desktops: Desktop[]; devices: Device[]; mine: Set<string> };
type Pending = { kind: 'desktop'; item: Desktop } | { kind: 'device'; item: Device };

/** The account's desktops and the phones and browsers paired with them, each removable from here. */
export function AccountDevices({ source }: { source?: Source } = {}) {
  const [dir, setDir] = useKept<Directory | null>(source ?? null, 'account devices', null);
  const [error, setError] = useState('');
  const [pending, setPending] = useState<Pending | null>(null);
  const [busy, setBusy] = useState(false);

  const load = useCallback(async () => {
    setError('');
    try {
      const { data: { session } } = await supabase.auth.getSession();
      if (!session) { setError('Sign in under Account to see your devices.'); return; }
      const owner = session.user.id;
      const [hosts, requests] = await Promise.all([
        supabase.from('spawnt_desktops').select('id,name,last_seen_at').eq('user_id', owner),
        supabase.from('spawnt_device_requests').select('id,desktop_id,name,created_at').eq('user_id', owner).eq('revoked', false),
      ]);
      if (hosts.error || requests.error) throw new Error('the account service did not answer');
      const desktops = [...(hosts.data as Desktop[])].sort((a, b) => Date.parse(b.last_seen_at) - Date.parse(a.last_seen_at));
      const saved = await Promise.all(desktops.map((d) => savedDevice(owner, d.id).catch(() => undefined)));
      const mine = new Set(saved.map((s) => s?.offer.request_id).filter((id): id is string => Boolean(id)));
      setDir({ owner, desktops, devices: requests.data as Device[], mine });
    } catch (e) {
      setError(`Could not load your devices: ${e instanceof Error ? e.message : 'unknown error'}. Check your connection, then select Retry.`);
    }
  }, [setDir]);
  useEffect(() => { void load(); }, [load]);
  // A desktop that admits or drops a phone says so over the Remote link: the list updates at once.
  useDataChanged(source, ['devices'], () => void load(), 400);

  const remove = async (target: Pending) => {
    if (!dir || busy) return;
    setBusy(true);
    const query = target.kind === 'desktop'
      ? supabase.from('spawnt_desktops').delete().eq('user_id', dir.owner).eq('id', target.item.id)
      : supabase.from('spawnt_device_requests').delete().eq('user_id', dir.owner).eq('desktop_id', target.item.desktop_id).eq('id', target.item.id);
    const { error: failed } = await query;
    setBusy(false);
    setPending(null);
    if (failed) { setError(`${target.item.name} was not removed: the account service refused the change. Try again in a moment.`); return; }
    await load();
  };

  if (!dir) return <LoadingState loading={!error} error={error} what="your devices" onRetry={() => void load()} skeleton={<SkSettings rows={4} />} />;
  const now = Date.now();
  const since = (iso: string) => { const a = ago(iso, now); return a === 'now' ? 'just now' : a ? `${a} ago` : 'a while ago'; };
  const desktopName = (id: string) => dir.desktops.find((d) => d.id === id)?.name || 'a removed desktop';
  return (
    <>
      <Group title="Desktops">
        {dir.desktops.length === 0 && <EmptyState title="No desktops yet" reason="Sign in to Noyce on your computer with this account." />}
        {dir.desktops.map((d) => {
          const online = now - Date.parse(d.last_seen_at) < ONLINE_MS;
          return (
            <ListRow key={d.id} title={d.name} meta={online ? 'Online now' : `Last seen ${since(d.last_seen_at)}`}
              trail={<button type="button" className="icon-btn danger" aria-label={`Remove ${d.name}`} title="Remove" disabled={busy} onClick={() => setPending({ kind: 'desktop', item: d })}><Icon name="trash" size={15} /></button>} />
          );
        })}
      </Group>
      <Group title="Phones and browsers">
        {dir.devices.length === 0 && <EmptyState title="No paired devices" reason="A phone or browser appears here after it connects to one of your desktops." />}
        {dir.devices.map((d) => dir.mine.has(d.id)
          ? <ListRow key={`${d.desktop_id}-${d.id}`} title={`${d.name} (this device)`} meta={`Paired with ${desktopName(d.desktop_id)}. Sign out under Account to remove it.`} />
          : (
            <ListRow key={`${d.desktop_id}-${d.id}`} title={d.name} meta={`Paired with ${desktopName(d.desktop_id)} ${since(d.created_at)}`}
              trail={<button type="button" className="icon-btn danger" aria-label={`Remove ${d.name}`} title="Remove" disabled={busy} onClick={() => setPending({ kind: 'device', item: d })}><Icon name="trash" size={15} /></button>} />
          ))}
      </Group>
      {error && <p className="error" role="alert">{error}</p>}
      {source && <LostDevice source={source} />}
      {pending && (
        <Confirm
          title={`Remove ${pending.item.name}?`}
          body={pending.kind === 'desktop'
            ? 'Every phone and browser paired with it loses access. If Noyce is still running and signed in on that computer, it comes back to this list within a few seconds. To remove it for good, sign out of Noyce on that computer or turn off phone access there.'
            : 'It loses access to your desktops right away. If it is still signed in to your account it can pair again; sign out on it to stop that. If you lost it, use Remove a device everywhere instead.'}
          action="Remove"
          busyAction="Removing..."
          onConfirm={() => remove(pending)}
          onCancel={() => setPending(null)}
        />
      )}
    </>
  );
}
