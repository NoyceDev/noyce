// Settings > Machines: where agents run. This computer, then the SSH machines with Test, Edit
// (rename included) and Remove. Removing a machine forgets it only; repositories and chats stay.
import type { Source } from '../data/source';
import { Icon } from '../ui/Icon';
import { SshPanel } from '../shell/RemoteSession';
import { SignInSync } from './SignInSync';

export function MachinesSettings({ source }: { source: Source }) {
  return (
    <div className="machines-settings">
      <p className="set-desc">
        Agents run on this computer unless you pick another machine under Runs on in the folder chip above the message box.
        Add machines you reach over SSH here; Noyce uses your own SSH config, keys and ssh-agent.
      </p>
      <div className="dev-card" role="group" aria-label="This computer">
        <div className="dev-item">
          <Icon name="computer" size={16} />
          <span className="grow">
            <strong>This computer</strong><br />
            <span className="faint small">Agents start here by default.</span>
          </span>
          <span className="machine-state small" data-state="online"><Icon name="check" size={13} />Online</span>
        </div>
      </div>
      <SshPanel source={source} />
      <SignInSync source={source} />
    </div>
  );
}
