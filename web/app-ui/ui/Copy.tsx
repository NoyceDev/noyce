// Copies text, with a fallback for places where the Clipboard API is blocked (the desktop app,
// embedded pages), and a check that animates in to confirm.
import { useState } from 'react';
import { Icon } from './Icon';

export async function copyText(text: string, container: HTMLElement = document.body): Promise<boolean> {
  try {
    await navigator.clipboard.writeText(text);
    return true;
  } catch {
    // Selecting the hidden copy takes focus; it goes back where it was (a menu item, say).
    const was = document.activeElement as HTMLElement | null;
    const area = document.createElement('textarea');
    area.value = text;
    area.setAttribute('readonly', '');
    area.style.cssText = 'position:fixed;top:0;left:0;opacity:0;pointer-events:none';
    container.appendChild(area);
    area.select();
    let ok = false;
    try { ok = document.execCommand('copy'); } catch { ok = false; }
    area.remove();
    was?.focus();
    return ok;
  }
}

/** `role="menuitem"` inside a menu, so the arrow keys reach it. */
export function CopyButton({ text, label = 'Copy', role }: { text: string; label?: string; role?: 'menuitem' }) {
  const [state, setState] = useState<'idle' | 'done' | 'failed'>('idle');
  return (
    <button type="button" role={role} className="icon-btn copy-btn" data-state={state} aria-label={state === 'done' ? 'Copied' : label} title={state === 'failed' ? 'Could not copy' : state === 'done' ? 'Copied' : label}
      onClick={() => copyText(text).then((ok) => { setState(ok ? 'done' : 'failed'); window.setTimeout(() => setState('idle'), 1600); })}>
      {state === 'done' ? <span className="copy-check"><Icon name="check" size={15} /></span> : <Icon name="copy" size={15} />}
    </button>
  );
}
