// A notification opens the chat on the computer that sent it, whichever one is selected.
import { useCallback, useEffect, useRef, useState } from 'react';
import { openTapped } from '../../lib/notifications';
import { PUSHED_EVENT } from '../../lib/pushed';
import { tappedOn } from '../../lib/tapped';
import type { AccountSource } from '../data/account';
import type { Connection, Source } from '../data/source';
import { EmptyState } from '../ui/Primitives';
import { LoadingState, SkChat } from '../ui/Skeleton';
import { linkTone } from '../ui/link-status';

/** `finding`: the account has not said yet whether the computer is there. `gone`: it is not. */
export type Tapped = { at: string; is: 'finding' | 'gone' } | null;

type Does = {
  /** The chat on screen that no list has; looked for in the copies saved from other computers. */
  missing: string | null;
  select: (desktopId: string) => void;
  /** Reads the address again, as it is without the computer. */
  onRoute: () => void;
  say: (text: string) => void;
};

/** Follows what is tapped. Only the website and the phone app have more than one computer to go to. */
export function useTapped(source: Source, embedded: boolean, link: string, does: Does): Tapped {
  const phone = source.kind === 'account' && !embedded ? source as AccountSource : null;
  const [tapped, setTapped] = useState<Tapped>(null);
  const now = useRef(does);
  now.current = does;
  const turn = useRef(0);
  /** Told once when the computer of the tapped chat does not answer. */
  const awaited = useRef(false);
  /** On the way to a computer that was named: nothing else is looked for meanwhile. */
  const going = useRef(false);

  const goTo = useCallback(async (desktop: string, at: string) => {
    if (!phone) return;
    const mine = ++turn.current;
    awaited.current = true;
    setTapped(null);
    going.current = !phone.isSelected(desktop);
    if (!going.current) return;
    let selected = false;
    // Another tap, or the person went elsewhere before the computer was found.
    const over = () => mine !== turn.current || (!selected && window.location.hash !== at);
    const select = () => { selected = true; now.current.select(desktop); };
    try {
      // Its chats are saved here, so it is one of theirs: what is saved shows before the account answers.
      const saved = (await phone.savedOn()).includes(desktop);
      if (over()) return;
      if (saved) select(); else setTapped({ at, is: 'finding' });
      for (;;) {
        const there = await phone.connection.hasHost(desktop).catch(() => null);
        if (over()) return;
        if (there === false) return setTapped({ at, is: 'gone' });
        if (there) break;
        await new Promise((again) => { setTimeout(again, 3000); });
        if (over() || phone.connection.state === 'signed-out') return;
      }
      if (!selected) select();
      setTapped(null);
      now.current.say(`Switched to ${phone.connection.hosts.find((it) => it.id === desktop)?.name}`);
    } finally {
      if (mine === turn.current) going.current = false;
    }
  }, [phone]);

  useEffect(() => {
    if (!phone) return undefined;
    const look = () => {
      const { desktop, hash } = tappedOn(window.location.hash);
      if (!desktop) return;
      window.history.replaceState(null, '', `${window.location.pathname}${window.location.search}${hash}`);
      now.current.onRoute();
      void goTo(desktop, hash);
    };
    const sw = typeof navigator !== 'undefined' ? navigator.serviceWorker : undefined;
    const heard = ({ data, ports }: MessageEvent<{ type?: string; url?: string }>) => {
      if (data?.type === 'noyce:shows') ports[0]?.postMessage((window as { noyceShows?: (url?: string) => boolean }).noyceShows?.(data.url) === true);
      if (data?.type !== 'noyce:push') return;
      window.dispatchEvent(new Event(PUSHED_EVENT));
      // One on screen hears it from the computer; this one may be asleep until it is looked at.
      if (document.hidden) void phone.wake(data.url).catch(() => undefined);
    };
    openTapped();
    look();
    window.addEventListener('hashchange', look);
    sw?.addEventListener('message', heard);
    return () => { window.removeEventListener('hashchange', look); sw?.removeEventListener('message', heard); };
  }, [phone, goTo]);

  // An older computer does not say which one it is.
  const { missing } = does;
  const looked = useRef('');
  useEffect(() => {
    if (!phone || !missing || going.current || looked.current === missing) return;
    looked.current = missing;
    void phone.savedOn(missing).then(([only]) => { if (only && !going.current && now.current.missing === missing) void goTo(only, tappedOn(window.location.hash).hash); }).catch(() => undefined);
  }, [phone, missing, goTo]);

  useEffect(() => {
    if (!awaited.current) return;
    if (link === 'ready') awaited.current = false;
    if (link !== 'offline') return;
    awaited.current = false;
    if (!now.current.missing) now.current.say(`${phone?.connection.desktopName || 'Your computer'} is not answering. This is what is saved here.`);
  }, [link, phone]);

  return tapped;
}

/** In place of a chat that is not in the list, when that says nothing about the chat itself; else null. */
export function chatOutOfReach({ tapped, hash, link, connection, onHome }: { tapped: Tapped; hash: string; link: string; connection?: Connection; onHome: () => void }) {
  const mine = tapped?.at === hash ? tapped.is : null;
  const name = connection?.desktopName || 'Your computer';
  const home = <button type="button" className="btn" onClick={onHome}>Back to Home</button>;
  if (mine === 'gone') {
    return <EmptyState size="fill" title="This computer is not in your account" reason="The chat is on a computer that was removed. To open it again, sign in to Noyce on that computer." action={home} />;
  }
  if (link === 'approving') {
    return <EmptyState size="fill" title={`${name} has not accepted this device yet`} reason={connection?.reason || 'Open Noyce on it and choose Accept. The chat opens here on its own.'} action={home} />;
  }
  if (mine === 'finding' || linkTone(link) === 'pending') return <LoadingState loading what="this chat" skeleton={<SkChat />} />;
  if (link === 'offline') {
    return (
      <EmptyState size="fill" title={`${name} is not answering`} reason={`${connection?.reason ? `${connection.reason} ` : ''}This chat is not saved on this device.`}
        action={<div className="row">{home}{connection?.reconnect && <button type="button" className="btn primary" onClick={() => connection.reconnect!()}>Try again</button>}</div>} />
    );
  }
  return null;
}
