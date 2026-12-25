// Clears the conversation with Jake, after asking. In his settings and behind his name.
import { useState } from 'react';
import type { Source } from '../../data/source';
import { askJake } from '../../data/jake';
import { Confirm } from '../Confirm';
import { useStillInCopies } from '../ChatCopies';

export function ClearChat({ source, className, onDone }: { source: Source; className: string; onDone?: () => void }) {
  const [asking, setAsking] = useState(false);
  const [keep, setKeep] = useState(true);
  const [error, setError] = useState('');
  const inCopies = useStillInCopies(source, asking ? 'jake' : null);
  const close = () => { setAsking(false); setError(''); };
  const clear = async () => {
    try { await askJake(source, 'clear', { keep_important: keep }); close(); onDone?.(); } catch (e) { setError((e as Error).message); }
  };
  return (
    <>
      <button type="button" className={className} onClick={() => { setKeep(true); setAsking(true); }}>Clear chat</button>
      {asking && (
        <Confirm title="Clear the chat with Jake?" action="Clear chat" busyAction="Clearing" onCancel={close} onConfirm={clear}
          body={`The messages and files in it are deleted from Noyce${inCopies ? '' : ' and cannot be brought back'}. Reminders, lists, tasks and what he knows about you stay, and so does what waits for your answer.${inCopies}`}>
          <label className="jake-check"><input type="checkbox" className="control-check" checked={keep} onChange={(e) => setKeep(e.target.checked)} /><span>Keep important messages</span></label>
          {error && <p className="error" role="alert">{error}</p>}
        </Confirm>
      )}
    </>
  );
}
