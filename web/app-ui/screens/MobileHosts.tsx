import { useRef, useState } from 'react';
import { hostPaused, type PairedHost } from '../data/host-selection';
import type { RemoteToggleState, Source } from '../data/source';
import { REMOTE_ON_LOCK, REMOTE_SWITCH, REMOTE_SWITCH_PLACE, phoneChatsText, remoteToggleRunner, type RemoteTogglePatch } from '../ui/remote-toggle';
import { announceChange } from '../data/changes';
import { Icon } from '../ui/Icon';
import { hostOfflineStatus } from '../ui/link-status';
import { EmptyState } from '../ui/Primitives';
import { Confirm } from '../ui/Confirm';
import { reason } from '../ui/format';
import { LostDevice } from './LostDevice';
import { Row, Switch } from './Settings';

export function MobileHosts({
  source,
  hosts,
  activeHostId,
  linkState,
  remoteToggle,
  onSelectHost,
  onOpenDevicesSettings,
  onRemoteToggleUpdated,
}: {
  source: Source;
  hosts: PairedHost[];
  activeHostId: string;
  linkState: string;
  remoteToggle: RemoteToggleState | null;
  onSelectHost: (id: string) => void;
  onOpenDevicesSettings: () => void;
  onRemoteToggleUpdated: (next: RemoteToggleState) => void;
}) {
  const [pending, setPending] = useState(false);
  const [removing, setRemoving] = useState<PairedHost | null>(null);
  const [removeError, setRemoveError] = useState('');
  const forget = source.connection?.forgetHost?.bind(source.connection);
  const remove = async (host: PairedHost) => {
    setRemoveError('');
    try {
      await forget?.(host.id);
    } catch (error) {
      setRemoveError(`${host.name} was not removed: ${reason(error, 'the account service did not answer')}.`);
    } finally {
      setRemoving(null);
    }
  };
  const [toggleError, setToggleError] = useState('');
  const runner = useRef<ReturnType<typeof remoteToggleRunner> | null>(null);
  // Only the computer itself can turn its Remote access on or off; a phone shows it read-only.
  const canToggle = source.kind === 'local' && Boolean(source.setRemoteToggle);
  const toggleRemote = async (patch: RemoteTogglePatch) => {
    if (!source.setRemoteToggle || !remoteToggle) return;
    runner.current ??= remoteToggleRunner((next) => source.setRemoteToggle!(next));
    setPending(true);
    setToggleError('');
    const result = await runner.current.run(patch, remoteToggle);
    setPending(runner.current.busy);
    if (!result) return;
    onRemoteToggleUpdated(result.state);
    setToggleError(result.error);
    if (!result.error) announceChange(source, ['devices']);
  };

  return (
    <main className="panel page mobile-hub-page" aria-labelledby="hosts-title">
      <div className="page-inner">
        <div className="page-head">
          <h1 id="hosts-title">Hosts</h1>
          <button type="button" className="btn outline" onClick={onOpenDevicesSettings}>
            <Icon name="settings" size={14} />Pair host
          </button>
        </div>

        {hosts.length === 0 ? (
          <EmptyState
            title={source.kind === 'local' ? 'This computer' : 'No computers yet'}
            reason={source.kind === 'local'
              ? 'Manage whether this desktop accepts Remote connections when unattended or locked.'
              : 'In Noyce on your computer, sign in with this account and turn on Remote in Settings > Devices and phone.'}
          />
        ) : (
          <div className="set-group">
            <div className="set-card" role="list" aria-label="Paired computers">
              {hosts.map((host) => {
                const isCurrent = host.id === activeHostId;
                const off = !host.remoteEnabled || hostPaused(host);
                // The row shows the name: the status never repeats it.
                const statusText = off
                  ? (host.online ? `Remote is off. Turn it on in Noyce there: ${REMOTE_SWITCH_PLACE}.` : hostOfflineStatus(false))
                  : isCurrent
                    ? (linkState === 'ready' ? 'Connected' : 'Connecting...')
                    : host.lost ? 'Reported lost' : host.online
                      ? 'Online'
                      : hostOfflineStatus(true);
                return (
                  <div key={host.id} className="set-row" role="listitem">
                    <span
                      className={`host-dot ${host.online && host.remoteEnabled && !hostPaused(host) ? 'online' : 'offline'}`}
                      aria-hidden="true"
                    />
                    <div className="grow">
                      <div className="profile-title-row">
                        <strong>{host.name}</strong>
                        {isCurrent && <span className="status ok">Selected</span>}
                      </div>
                      <div className="set-desc">{statusText}</div>
                    </div>
                    {isCurrent && <Icon name="check" size={16} />}
                    {!isCurrent && host.remoteEnabled && (
                      <button type="button" className="btn outline" onClick={() => onSelectHost(host.id)}>
                        Switch
                      </button>
                    )}
                    {!host.online && forget && (
                      <button type="button" className="icon-btn danger" aria-label={`Remove ${host.name}`} title="Remove" onClick={() => setRemoving(host)}>
                        <Icon name="trash" size={15} />
                      </button>
                    )}
                  </div>
                );
              })}
            </div>
            {removeError && <p className="error" role="alert">{removeError}</p>}
          </div>
        )}
        {removing && (
          <Confirm
            title={`Remove ${removing.name}?`}
            body="It leaves your account and this phone forgets it. If Noyce still runs signed in on that computer, it comes back within a few seconds."
            action="Remove"
            busyAction="Removing..."
            onConfirm={() => remove(removing)}
            onCancel={() => setRemoving(null)}
          />
        )}

        {remoteToggle && source.setRemoteToggle && (
          <div className="set-group" style={{ marginTop: 18 }}>
            <div className="set-card">
              <Row
                title={canToggle ? REMOTE_SWITCH : `Remote access (${remoteToggle.host_name || 'this computer'})`}
                desc={!canToggle
                  ? `${remoteToggle.share_all ? 'Every chat on that computer shows here, except those turned off there.' : 'The chats picked on that computer show here. To see another one, turn on Show on phone in its Overview there.'} To turn Remote off, use ${REMOTE_SWITCH_PLACE} in Noyce on that computer.`
                  : remoteToggle.effective_enabled
                    ? phoneChatsText(remoteToggle.share_all)
                    : 'Off: no phone push notifications or Remote connections leave this computer.'}
              >
                {canToggle && (
                  <Switch
                    on={remoteToggle.enabled}
                    label={REMOTE_SWITCH}
                    disabled={pending}
                    onChange={(enabled) => void toggleRemote({ enabled })}
                  />
                )}
              </Row>
              {canToggle && (
                <Row
                  title={REMOTE_ON_LOCK}
                  desc="While the switch is off, phones can reach this computer whenever its screen is locked."
                >
                  <Switch
                    on={remoteToggle.auto_on_lock}
                    label={REMOTE_ON_LOCK}
                    disabled={pending}
                    onChange={(auto_on_lock) => void toggleRemote({ auto_on_lock })}
                  />
                </Row>
              )}
              {toggleError && <p className="error" role="alert">{toggleError}</p>}
            </div>
          </div>
        )}
        <LostDevice source={source} />
      </div>
    </main>
  );
}
