import type { PairedHost } from '../data/host-selection';
import type { RemoteToggleState, Source } from '../data/source';
import { announceChange } from '../data/changes';
import { Icon } from '../ui/Icon';
import { hostOfflineStatus } from '../ui/link-status';
import { EmptyState } from '../ui/Primitives';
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
  const toggleRemote = async (patch: { enabled?: boolean; auto_on_lock?: boolean }) => {
    if (!source.setRemoteToggle) return;
    try {
      const next = await source.setRemoteToggle(patch);
      onRemoteToggleUpdated(next);
      announceChange(source, ['devices']);
    } catch {
      // handled cleanly by live state
    }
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
            title="This computer"
            reason={source.kind === 'local'
              ? 'Manage whether this desktop accepts Remote connections when unattended or locked.'
              : 'No Remote computers are paired to this account yet. Pair a laptop or BYOVM host from Desktop Settings.'}
          />
        ) : (
          <div className="set-group">
            <div className="set-card" role="list" aria-label="Paired computers">
              {hosts.map((host) => {
                const isCurrent = host.id === activeHostId;
                const statusText = !host.remoteEnabled
                  ? hostOfflineStatus(host.name, false)
                  : isCurrent
                    ? (linkState === 'ready' ? 'Connected' : 'Connecting...')
                    : host.online
                      ? 'Online'
                      : hostOfflineStatus(host.name, true);
                return (
                  <div key={host.id} className="set-row" role="listitem">
                    <span
                      className={`host-dot ${host.online && host.remoteEnabled ? 'online' : 'offline'}`}
                      aria-hidden="true"
                    />
                    <div className="grow">
                      <div className="profile-title-row">
                        <strong>{host.name}</strong>
                        {isCurrent && <span className="status ok">Selected</span>}
                      </div>
                      <div className="set-desc">{statusText}</div>
                    </div>
                    {isCurrent ? (
                      <Icon name="check" size={16} />
                    ) : (
                      <button
                        type="button"
                        className="btn outline"
                        disabled={!host.remoteEnabled}
                        onClick={() => onSelectHost(host.id)}
                      >
                        Switch
                      </button>
                    )}
                  </div>
                );
              })}
            </div>
          </div>
        )}

        {remoteToggle && source.setRemoteToggle && (
          <div className="set-group" style={{ marginTop: 18 }}>
            <div className="set-card">
              <Row
                title={`Remote access (${remoteToggle.host_name || 'this computer'})`}
                desc={remoteToggle.effective_enabled
                  ? 'Paired phones and Remote browsers can reach exposed chats.'
                  : 'Remote is paused: no phone push notifications or Remote connections leave this computer.'}
              >
                <Switch
                  on={remoteToggle.enabled}
                  label="Enable Remote access on this host"
                  onChange={(enabled) => void toggleRemote({ enabled })}
                />
              </Row>
              <Row
                title="Auto-enable when screen locks"
                desc="Temporarily turn Remote on whenever you lock this computer, then restore when unlocked."
              >
                <Switch
                  on={remoteToggle.auto_on_lock}
                  label="Auto-enable when screen locks"
                  onChange={(auto_on_lock) => void toggleRemote({ auto_on_lock })}
                />
              </Row>
            </div>
          </div>
        )}
      </div>
    </main>
  );
}
