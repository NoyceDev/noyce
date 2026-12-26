import { useState } from 'react';
import type { Source } from '../data/source';
import { Icon } from './Icon';
import { useTransientNotice } from './live';
import { Toast } from './Toast';

const reason = (e: unknown) => (e instanceof Error ? e.message : String(e)).replace(/\.$/, '');

/**
 * What the viewer shows for a file it cannot render: why, and a way out through the computer's own
 * apps. The daemon opens the file there, only when it is inside the project or a chat attachment.
 */
export function OpenExternalFile({ source, sessionId, path, what = "Noyce can't show this file type here.", remote = false, compact = false }: {
  source: Source; sessionId: string; path: string; what?: string;
  /** The file is on another machine (an SSH target), so an app on this computer cannot open it. */
  remote?: boolean; compact?: boolean;
}) {
  const [busy, setBusy] = useState<'open' | 'reveal' | null>(null);
  const [note, setNote] = useState('');
  const toast = useTransientNotice();
  const [, say] = toast;
  // On a phone or the web, the file is opened on the computer that runs Noyce.
  const elsewhere = source.kind === 'account';
  const run = (kind: 'open' | 'reveal') => {
    setBusy(kind); setNote(''); say('');
    source.command({ type: kind === 'open' ? 'open_file' : 'reveal_file', session_id: sessionId, path }, 'open_file_ack')
      .then(() => say(kind === 'open' ? 'Opened in your default app.' : 'Showing the file in its folder.'))
      .catch((e: unknown) => { setNote(`Could not ${kind === 'open' ? 'open the file' : 'show the file in its folder'}: ${reason(e)}. Try again, or open it from your file manager.`); })
      .finally(() => setBusy(null));
  };
  return (
    <div className={`file-fallback${compact ? ' compact' : ''}`}>
      <p className="file-fallback-text">{what}{remote ? ' It is on another machine, so Noyce cannot open it with an app on this computer. Save it to your device first.' : ''}</p>
      {!remote && (
        <>
          <div className="file-fallback-actions">
            <button type="button" className="btn primary" disabled={busy !== null} onClick={() => run('open')}><Icon name="external" size={15} />{busy === 'open' ? 'Opening...' : 'Open in external app'}</button>
            <button type="button" className="btn" disabled={busy !== null} onClick={() => run('reveal')}>{busy === 'reveal' ? 'Opening...' : 'Show in folder'}</button>
          </div>
          {elsewhere && <p className="small faint">This opens the file on the computer running Noyce, not on this device.</p>}
        </>
      )}
      {note && <p className="small error" role="alert">{note}</p>}
      <Toast of={toast} />
    </div>
  );
}
