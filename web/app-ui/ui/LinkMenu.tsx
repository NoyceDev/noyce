import { useEffect, useRef, useState } from 'react';
import { copyText } from './Copy';
import { Icon } from './Icon';
import { openExternalLink, openLink, paneAvailable, webLinkOf } from './links';

type Open = { url: string; x: number; y: number };

/** Noyce's own right-click menu for web links: open in Noyce's browser, open externally, or copy the address. */
export function LinkMenu() {
  const [menu, setMenu] = useState<Open | null>(null);
  const [note, setNote] = useState('');
  const ref = useRef<HTMLDivElement>(null);
  const returnTo = useRef<HTMLElement | null>(null);
  useEffect(() => {
    const onContext = (event: MouseEvent) => {
      const link = webLinkOf(event.target);
      if (!link || link.anchor.hasAttribute('data-no-link-menu')) return;
      event.preventDefault();
      returnTo.current = document.activeElement as HTMLElement | null;
      // The keyboard menu key reports no pointer position: anchor the menu to the link.
      const box = link.anchor.getBoundingClientRect();
      const keyboard = event.clientX === 0 && event.clientY === 0;
      setMenu({ url: link.url, x: keyboard ? box.left : event.clientX, y: keyboard ? box.bottom : event.clientY });
    };
    document.addEventListener('contextmenu', onContext);
    return () => document.removeEventListener('contextmenu', onContext);
  }, []);
  const close = (restore = false) => { setMenu(null); if (restore) returnTo.current?.focus?.(); };
  useEffect(() => {
    if (!menu) return;
    const items = () => [...(ref.current?.querySelectorAll<HTMLButtonElement>('button:not(:disabled)') ?? [])];
    items()[0]?.focus();
    const away = (event: Event) => { if (!ref.current?.contains(event.target as Node)) close(); };
    const dismiss = () => close();
    document.addEventListener('pointerdown', away, true);
    window.addEventListener('resize', dismiss);
    window.addEventListener('blur', dismiss);
    document.addEventListener('scroll', dismiss, true);
    return () => {
      document.removeEventListener('pointerdown', away, true);
      window.removeEventListener('resize', dismiss);
      window.removeEventListener('blur', dismiss);
      document.removeEventListener('scroll', dismiss, true);
    };
  }, [menu]);
  useEffect(() => {
    if (!note) return;
    const timer = window.setTimeout(() => setNote(''), 2400);
    return () => window.clearTimeout(timer);
  }, [note]);
  // Keep the menu inside the window.
  const [left, top] = menu ? [Math.max(8, Math.min(menu.x, window.innerWidth - 248)), Math.max(8, Math.min(menu.y, window.innerHeight - 160))] : [0, 0];
  const onKeyDown = (event: React.KeyboardEvent) => {
    if (event.key === 'Escape') { event.preventDefault(); close(true); return; }
    if (event.key === 'Tab') { event.preventDefault(); close(true); return; }
    if (event.key !== 'ArrowDown' && event.key !== 'ArrowUp' && event.key !== 'Home' && event.key !== 'End') return;
    event.preventDefault();
    const items = [...(ref.current?.querySelectorAll<HTMLButtonElement>('button:not(:disabled)') ?? [])];
    const at = items.indexOf(document.activeElement as HTMLButtonElement);
    const next = event.key === 'Home' ? 0 : event.key === 'End' ? items.length - 1 : (at + (event.key === 'ArrowDown' ? 1 : -1) + items.length) % items.length;
    items[next]?.focus();
  };
  const inPane = menu ? paneAvailable() : false;
  return (
    <>
      {menu && (
        <div ref={ref} className="menu link-menu" role="menu" aria-label="Link" style={{ position: 'fixed', left, top, zIndex: 90, minWidth: 220 }} onKeyDown={onKeyDown}>
          <button type="button" role="menuitem" className="menu-item" disabled={!inPane} title={inPane ? undefined : 'The Noyce browser is part of the desktop app, in a chat.'} onClick={() => { const url = menu.url; close(); openLink(url); }}><Icon name="globe" size={14} /><span className="grow">Open in Noyce browser</span></button>
          <button type="button" role="menuitem" className="menu-item" onClick={() => { const url = menu.url; close(); openExternalLink(url); }}><Icon name="external" size={14} /><span className="grow">Open in external browser</span></button>
          <button type="button" role="menuitem" className="menu-item" onClick={() => { const url = menu.url; close(true); void copyText(url).then((ok) => setNote(ok ? 'Link address copied.' : 'Could not copy the link address. Select it in the address bar instead.')); }}><Icon name="copy" size={14} /><span className="grow">Copy link address</span></button>
        </div>
      )}
      <div className="sr-only" role="status" aria-live="polite">{note}</div>
      {note && <p className="toast link-menu-note" aria-hidden="true">{note}</p>}
    </>
  );
}
