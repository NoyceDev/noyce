// The Overview's Show on phone row: shares this one chat with Remote. Remote for the whole computer is
// a separate switch, so a line under the row names the computer when that one is in the way, and fixes it.
import { useCallback, useEffect, useState } from 'react';
import type { Chat, RemoteToggleState, Source } from '../data/source';
import { announceChange, useDataChanged } from '../data/changes';
import { reason } from '../ui/format';
import { remoteBlock, remoteToggleError } from '../ui/remote-toggle';
import { Switch } from '../screens/Settings';
import { onDesktopAccountChanged, type DesktopAccountSession } from '../ui/account-status';
import { Confirm } from '../ui/Confirm';
import { Icon } from '../ui/Icon';

export function RemoteRow({ source, chat, onSignIn }: { source: Source; chat: Chat; onSignIn?: () => void }) {
  const local = source.kind === 'local';
  const [shared, setShared] = useState(Boolean(chat.remoteExposed));
  const [toggle, setToggle] = useState<RemoteToggleState | null>(null);
  const [signedIn, setSignedIn] = useState<boolean | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [confirming, setConfirming] = useState(false);
  useEffect(() => { setShared(Boolean(chat.remoteExposed)); }, [chat.id, chat.remoteExposed]);

  // Only this computer can fix its own Remote; a phone reading this is already connected.
  const load = useCallback(() => {
    if (!local) return;
    source.remoteToggle?.().then(setToggle).catch(() => setToggle(null));
    source.desktop?.get<DesktopAccountSession>('auth/session').then((s) => setSignedIn(s.paired)).catch(() => setSignedIn(null));
  }, [source, local]);
  useEffect(() => { load(); return onDesktopAccountChanged(load); }, [load]);
  useDataChanged(source, ['devices', 'settings'], load);

  // A phone can stop sharing a chat, but only the computer can share one.
  if (!source.setChatRemote || (!local && !shared)) return null;

  const run = async (work: () => Promise<void>, failed: (cause: unknown) => string) => {
    if (busy) return;
    setBusy(true);
    setError('');
    try { await work(); } catch (cause) { setError(failed(cause)); } finally { setBusy(false); }
  };
  const share = (on: boolean) => run(async () => {
    setShared(await source.setChatRemote!(chat.id, on));
    announceChange(source, ['chats']);
  }, (cause) => `Remote did not change for this chat: ${reason(cause, 'the computer did not answer')}. Try again.`);
  const turnOn = () => run(async () => {
    setToggle(await source.setRemoteToggle!({ enabled: true }));
    announceChange(source, ['devices']);
  }, remoteToggleError);

  const block = local && shared ? remoteBlock(toggle, signedIn) : null;
  return (
    <>
      <div className="ov-row ov-remote" role="group" aria-label="Show on phone">
        <Icon name="cloud" />
        <span className="grow" title="Shares only this chat with your phone">Show on phone</span>
        <Switch label="Show this chat on your phone" on={shared} disabled={busy} onChange={(on) => { if (local) void share(on); else setConfirming(true); }} />
      </div>
      {block && (
        <div className="ov-note" role="status">
          <Icon name="computer" size={14} />
          <span>{block.text}</span>
          {block.fix === 'turn-on'
            ? <button type="button" className="link-btn" aria-label="Turn on Remote" disabled={busy} onClick={() => void turnOn()}>Turn on</button>
            : onSignIn && <button type="button" className="link-btn" onClick={onSignIn}>Sign in</button>}
        </div>
      )}
      {error && <p className="error ov-note" role="alert">{error}</p>}
      {confirming && <Confirm title="Stop sharing this chat?" body="It leaves this phone. To open it here again, turn on Show on phone in its Overview in Noyce on the computer." action="Stop sharing"
        onCancel={() => setConfirming(false)} onConfirm={() => { setConfirming(false); void share(false); }} />}
    </>
  );
}
