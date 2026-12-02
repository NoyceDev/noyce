// Copies text, with a fallback for places where the Clipboard API is blocked (the desktop app,
// embedded pages), and a check that animates in to confirm.
import { useState } from 'react';
import { Icon } from './Icon';

export async function copyText(text: string, container: HTMLElement = document.body): Promise<boolean> {
  try {
    await navigator.clipboard.writeText(text);
    return true;
  } catch {
    const area = document.createElement('textarea');
    area.value = text;
    area.setAttribute('readonly', '');
    area.style.cssText = 'position:fixed;top:0;left:0;opacity:0;pointer-events:none';
    container.appendChild(area);
    area.select();
    let ok = false;
    try { ok = document.execCommand('copy'); } catch { ok = false; }
    area.remove();
    return ok;
  }
}

export function CopyButton({ text, label = 'Copy' }: { text: string; label?: string }) {
  const [state, setState] = useState<'idle' | 'done' | 'failed'>('idle');
  return (
    <button type="button" className="icon-btn copy-btn" data-state={state} aria-label={state === 'done' ? 'Copied' : label} title={state === 'failed' ? 'Could not copy' : undefined}
      onClick={() => copyText(text).then((ok) => { setState(ok ? 'done' : 'failed'); window.setTimeout(() => setState('idle'), 1600); })}>
      {state === 'done' ? <span className="copy-check"><Icon name="check" size={15} /></span> : <Icon name="copy" size={15} />}
    </button>
  );
}
