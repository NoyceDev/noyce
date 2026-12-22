// The Overview's machine row: where this chat runs, whether that machine is connected, and a
// link to Settings > Machines. Machine administration itself lives in Settings.
import type { Chat, Source } from '../data/source';
import { originName, originOfWorkspace } from '../data/limits-origin';
import { chatMachine, isRemoteChat } from '../data/machines';
import { useMachines } from '../data/use-machines';
import { Icon } from '../ui/Icon';

const CONNECTION: Record<string, { text: string; state: 'online' | 'offline' | 'untested' }> = {
  connected: { text: 'Connected', state: 'online' },
  reconnecting: { text: 'Disconnected, reconnecting', state: 'offline' },
  detached: { text: 'Detached, agent keeps running there', state: 'untested' },
  disconnected: { text: 'Disconnected', state: 'offline' },
  ended: { text: 'Agent ended', state: 'untested' },
  unknown: { text: 'Connection not known', state: 'untested' },
};

export function MachineRow({ source, chat, onManage }: { source: Source; chat: Chat; onManage?: () => void }) {
  const remote = isRemoteChat(chat);
  const { inventory, error } = useMachines(source, { enabled: remote, pollMs: remote ? 10000 : undefined });
  const where = chatMachine(chat, inventory);
  const distro = originOfWorkspace(chat.workspace);
  const name = where ? where.name : distro ? originName(distro) : source.kind === 'local' ? 'This computer' : 'Your desktop';
  // Away from the desktop, this console cannot vouch for the desktop's own connection.
  const status = where ? (inventory ? CONNECTION[where.connection] : { text: error ? 'Could not read the connection' : 'Checking the connection', state: 'untested' as const })
    : source.kind === 'local' ? { text: 'Online', state: 'online' as const } : null;
  return (
    <div className="ov-row ov-machine" role="group" aria-label="Machine">
      <Icon name={where ? (where.disconnected ? 'wifi-off' : 'server') : 'computer'} />
      <span className="grow machine-name" title={`Runs on ${name}${status ? `: ${status.text}` : ''}`}>
        <span className="ellipsis"><span className="sr-only">Runs on </span>{name}</span>
        {status && <span className="machine-dot" data-state={status.state} aria-hidden="true" />}
        {status && <span className="sr-only">{status.text}</span>}
      </span>
      {onManage && <button type="button" className="icon-btn" aria-label="Manage machine" title="Manage machine in Settings" onClick={onManage}><Icon name="settings" size={15} /></button>}
    </div>
  );
}
