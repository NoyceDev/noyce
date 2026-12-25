import { useEffect, useRef, useState } from 'react';
import type { Connection } from '../data/source';
import { Confirm } from '../ui/Confirm';

/** The dialog waits for a pause this long, so it never takes a key meant for a message. */
const TYPING_MS = 3000;

/** Asks once per outage whether to use another computer while the selected one does not answer. */
export function SwitchComputer({ connection, onSwitch }: { connection: Connection; onSwitch: (id: string) => void }) {
  const [offer, setOffer] = useState(connection.switchOffer ?? null);
  const [paused, setPaused] = useState(false);
  const typedAt = useRef(0);
  useEffect(() => {
    const sync = () => setOffer(connection.switchOffer ?? null);
    sync();
    return connection.onChange(sync);
  }, [connection]);
  useEffect(() => {
    const typed = () => { typedAt.current = Date.now(); };
    window.addEventListener('input', typed, true);
    return () => window.removeEventListener('input', typed, true);
  }, []);
  useEffect(() => {
    setPaused(false);
    if (!offer) return;
    let timer = 0;
    const look = () => {
      const left = typedAt.current + TYPING_MS - Date.now();
      if (left <= 0) setPaused(true); else timer = window.setTimeout(look, left);
    };
    look();
    return () => window.clearTimeout(timer);
  }, [offer]);
  if (!offer || !paused) return null;
  const away = connection.desktopName || 'Your computer';
  return (
    <Confirm tone="primary" title={`${offer.off ? `Remote is off on ${away}` : `${away} is not answering`}. Switch to ${offer.name}?`}
      body={`Chats on ${away} stay there, and so does what you have typed in them.${offer.approved ? '' : ` ${offer.name} has not accepted this device yet: someone has to accept it in Noyce there first.`}`}
      action="Switch" cancelLabel="Keep waiting" onCancel={() => connection.keepWaiting?.()}
      onConfirm={() => onSwitch(offer.id)} />
  );
}
