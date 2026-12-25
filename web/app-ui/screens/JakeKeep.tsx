// Settings > Jake, only while there is something to say: two of him met and the person keeps one,
// or he is still moving into the account.
import { useState } from 'react';
import { askJake, type JakeMachines, type JakeState } from '../data/jake';
import type { Source } from '../data/source';
import { AskButton } from '../ui/Confirm';
import { Group, Row } from './Settings';

export function JakeKeep({ source, machines, onState }: { source: Source; machines: JakeMachines; onState: (state: JakeState) => void }) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const { choose, progress } = machines;
  if (!choose && !progress) return null;
  const keep = (mine: boolean) => {
    setBusy(true); setError('');
    return askJake(source, 'keep', { this: mine }).then(onState, (e: Error) => setError(e.message)).finally(() => setBusy(false));
  };
  // Which one goes is decided where one of them is.
  const phone = source.kind === 'account';
  return (
    <Group title={choose === 'which' ? 'Which Jake do you keep?' : choose ? 'Jake lives in your account now' : 'Moving into your account'}>
      {choose === 'which' && <>
        <Row title="The one on this computer" desc="The one in your account makes room for him, on all your devices.">
          {!phone && <AskButton className="btn sm outline" disabled={busy} title="Keep the Jake of this computer?" action="Keep this one"
            body="The Jake in your account is replaced on all your devices. A copy of what he knew stays in Noyce's folder on this computer."
            onConfirm={() => keep(true)}>Keep this one</AskButton>}
        </Row>
        <Row title="The one in your account" desc="What Jake knows only on this computer makes room for him.">
          {!phone && <AskButton className="btn sm outline" disabled={busy} title="Keep the Jake in your account?" action="Keep that one"
            body="What Jake knows on this computer is replaced. A copy of it stays in Noyce's folder on this computer."
            onConfirm={() => keep(false)}>Keep that one</AskButton>}
        </Row>
        {phone && <p className="set-row set-desc">Choose in Noyce on that computer.</p>}
      </>}
      {choose === 'copy' && (
        <Row title="The one here is an older copy" desc="Add this computer below, under who can read him, and he goes on here with everything.">
          {!phone && <AskButton className="btn sm outline" disabled={busy} title="Go on with the copy?" action="Use the copy"
            body="Then there are two of him. The one here knows only what he knew when he last heard from your other computer. You can bring them together later."
            onConfirm={() => keep(true)}>Use the copy</AskButton>}
        </Row>
      )}
      {progress && <Row title={`${progress.done} of ${progress.of} things`} desc="You can go on using him, and close Noyce. The rest follows."><progress className="jake-moving" aria-label="Moving into your account" value={progress.done} max={progress.of} /></Row>}
      {error && <p className="set-row error" role="alert">{error}</p>}
    </Group>
  );
}
