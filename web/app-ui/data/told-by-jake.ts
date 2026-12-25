// What Jake wrote, from its notification, until the computer has sent his conversation.
import { useEffect, useRef, useState } from 'react';
import { dropPushed, PUSHED_EVENT } from '../../lib/pushed';
import type { AccountSource } from './account';
import type { JakeMessage, JakeThread } from './jake';
import type { Source } from './source';

export function useToldByJake(source: Source, thread: JakeThread | null): JakeMessage[] {
  const [told, setTold] = useState<JakeMessage | null>(null);
  const box = useRef('');
  const now = useRef(thread);
  now.current = thread;
  const look = useRef(() => undefined as void);
  look.current = () => {
    if (source.kind !== 'account' || document.hidden) return;
    const before = now.current;
    (source as AccountSource).pushedByJake?.().then((found) => {
      if (!found) return;
      if (now.current !== before) return void dropPushed(found.sealed);
      const { message } = found.it;
      box.current = found.sealed;
      setTold({ id: message.id, mine: false, text: message.text, at: message.at, about: null, task_id: null, error: null, reply_to: null, reactions: [], starred: false });
    }).catch(() => undefined);
  };
  useEffect(() => {
    const again = () => look.current();
    again();
    document.addEventListener('visibilitychange', again);
    window.addEventListener(PUSHED_EVENT, again);
    return () => { document.removeEventListener('visibilitychange', again); window.removeEventListener(PUSHED_EVENT, again); };
  }, [source]);
  // The conversation as the computer has it says the same and more.
  useEffect(() => {
    if (!thread || !box.current) return;
    void dropPushed(box.current);
    box.current = '';
    setTold(null);
  }, [thread]);
  return told && !thread?.messages.some((it) => it.id === told.id) ? [told] : [];
}
