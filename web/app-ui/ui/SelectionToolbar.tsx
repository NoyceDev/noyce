// The small toolbar over text selected in a chat's history: Ask in side chat and Quote.
// It shows once the selection is made (not while dragging), sits just above it inside the
// viewport, and goes away on Escape, when the selection is cleared, or when it scrolls out of
// view. Ctrl+L (Cmd+L) quotes and Ctrl+Shift+L asks in a side chat while history text is selected.

import { type RefObject, useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { Icon } from './Icon';
import { NOT_HISTORY, selectionShortcut, shortcutHint, toolbarPosition, type Rect, type SelectionAction } from './side-chat';

type Picked = { text: string; rect: Rect };

const element = (node: Node | null): Element | null => (node instanceof Element ? node : node?.parentElement ?? null);

/** The selection inside `root`'s chat history, or null (none, elsewhere, or scrolled out of view). */
function pickedIn(root: HTMLElement | null): Picked | null {
  const selection = typeof window === 'undefined' ? null : window.getSelection();
  if (!root || !selection || selection.isCollapsed || selection.rangeCount === 0) return null;
  const range = selection.getRangeAt(0);
  if (!root.contains(range.commonAncestorContainer)) return null;
  if ([selection.anchorNode, selection.focusNode].some((node) => element(node)?.closest(NOT_HISTORY))) return null;
  const text = selection.toString();
  if (!text.trim()) return null;
  const r = range.getBoundingClientRect();
  const box = root.getBoundingClientRect();
  if (r.bottom <= box.top || r.top >= box.bottom || (r.width === 0 && r.height === 0)) return null;
  return { text, rect: { left: r.left, right: r.right, top: Math.max(r.top, box.top), bottom: Math.min(r.bottom, box.bottom) } };
}

export function SelectionToolbar({ scroller, quoteBlocked, onQuote, onSide, onNotice }: {
  /** The chat's scrolling history. */
  scroller: RefObject<HTMLDivElement | null>;
  /** Why this chat cannot take a quote (no message box), or null when it can. */
  quoteBlocked: string | null;
  onQuote: (text: string) => void;
  onSide: (text: string) => void;
  /** Shows a short message, e.g. why Quote is not available here. */
  onNotice: (message: string) => void;
}) {
  const [picked, setPicked] = useState<Picked | null>(null);
  const [pos, setPos] = useState<{ left: number; top: number; placement: 'above' | 'below' } | null>(null);
  const bar = useRef<HTMLDivElement>(null);
  const dragging = useRef(false);
  // Escape hides the toolbar for this selection; a new selection brings it back.
  const dismissed = useRef<string | null>(null);
  const latest = useRef({ quoteBlocked, onQuote, onSide, onNotice });
  latest.current = { quoteBlocked, onQuote, onSide, onNotice };

  const update = useCallback(() => {
    if (dragging.current) { setPicked(null); return; }
    const next = pickedIn(scroller.current);
    if (!next) dismissed.current = null;
    setPicked(next && dismissed.current !== next.text ? next : null);
  }, [scroller]);

  const run = useCallback((action: SelectionAction, text: string) => {
    const { quoteBlocked: blocked, onQuote: quote, onSide: side, onNotice: notice } = latest.current;
    if (action === 'quote' && blocked) { notice(blocked); return; }
    window.getSelection()?.removeAllRanges();
    setPicked(null);
    if (action === 'quote') quote(text); else side(text);
  }, []);

  useEffect(() => {
    let frame = 0;
    const soon = () => {
      // A cleared selection ends an Escape, even when a new one follows within the same frame.
      if (window.getSelection()?.isCollapsed !== false) dismissed.current = null;
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(update);
    };
    const root = scroller.current;
    const down = (event: PointerEvent) => { if (event.button === 0) { dragging.current = true; dismissed.current = null; setPicked(null); } };
    const up = () => { if (!dragging.current) return; dragging.current = false; window.setTimeout(update, 0); };
    const key = (event: KeyboardEvent) => {
      const action = selectionShortcut(event);
      if (action) {
        const now = pickedIn(scroller.current);
        if (!now) return;
        event.preventDefault();
        event.stopPropagation();
        run(action, now.text);
        return;
      }
      const shown = pickedIn(scroller.current);
      if (!shown || dismissed.current === shown.text) return;
      if (event.key === 'Escape') {
        event.stopPropagation();
        dismissed.current = shown.text;
        setPicked(null);
      } else if (event.key === 'Tab' && !event.shiftKey && !event.ctrlKey && !event.metaKey && !event.altKey) {
        // Tab from the selected history moves into the toolbar first.
        const active = document.activeElement;
        if (bar.current && !bar.current.contains(active) && !(active instanceof Element && active.closest(NOT_HISTORY))) {
          const first = bar.current.querySelector('button');
          if (first) { event.preventDefault(); first.focus(); }
        }
      }
    };
    document.addEventListener('selectionchange', soon);
    root?.addEventListener('pointerdown', down);
    root?.addEventListener('scroll', soon, { passive: true });
    window.addEventListener('pointerup', up);
    window.addEventListener('pointercancel', up);
    window.addEventListener('resize', soon);
    window.addEventListener('keydown', key, true);
    return () => {
      cancelAnimationFrame(frame);
      document.removeEventListener('selectionchange', soon);
      root?.removeEventListener('pointerdown', down);
      root?.removeEventListener('scroll', soon);
      window.removeEventListener('pointerup', up);
      window.removeEventListener('pointercancel', up);
      window.removeEventListener('resize', soon);
      window.removeEventListener('keydown', key, true);
    };
  }, [scroller, update, run]);

  useLayoutEffect(() => {
    if (!picked || !bar.current) { setPos(null); return; }
    const touch = typeof matchMedia === 'function' && matchMedia('(pointer: coarse)').matches;
    setPos(toolbarPosition(picked.rect, { width: bar.current.offsetWidth, height: bar.current.offsetHeight }, { width: window.innerWidth, height: window.innerHeight }, { touch }));
  }, [picked, quoteBlocked]);

  if (!picked || typeof document === 'undefined') return null;
  const side = shortcutHint('side');
  const quote = shortcutHint('quote');
  const keep = (event: React.MouseEvent) => event.preventDefault();
  const arrows = (event: React.KeyboardEvent) => {
    const buttons = Array.from(bar.current?.querySelectorAll('button') ?? []);
    const at = buttons.indexOf(document.activeElement as HTMLButtonElement);
    if ((event.key === 'ArrowRight' || event.key === 'ArrowLeft') && at >= 0) {
      event.preventDefault();
      buttons[(at + (event.key === 'ArrowRight' ? 1 : buttons.length - 1)) % buttons.length]?.focus();
    } else if (event.key === 'Escape') {
      event.stopPropagation();
      dismissed.current = picked.text;
      setPicked(null);
    }
  };
  return createPortal(
    <div ref={bar} className="side-toolbar" role="toolbar" aria-label="Selected text" aria-orientation="horizontal" data-placement={pos?.placement}
      style={{ left: pos?.left ?? 0, top: pos?.top ?? 0, visibility: pos ? 'visible' : 'hidden' }} onKeyDown={arrows}>
      <button type="button" className="side-toolbar-btn" aria-keyshortcuts={side.aria} title={`Ask about this in a side chat (${side.label})`}
        onMouseDown={keep} onClick={() => run('side', picked.text)}>
        <Icon name="chats" size={15} /><span>Ask in side chat</span><kbd className="side-toolbar-key" aria-hidden="true">{side.label}</kbd>
      </button>
      {!quoteBlocked && <>
        <span className="side-toolbar-divider" aria-hidden="true" />
        <button type="button" className="side-toolbar-btn" aria-keyshortcuts={quote.aria} title={`Quote in the message box (${quote.label})`}
          onMouseDown={keep} onClick={() => run('quote', picked.text)}>
          <Icon name="quote" size={15} /><span>Quote</span><kbd className="side-toolbar-key" aria-hidden="true">{quote.label}</kbd>
        </button>
      </>}
    </div>,
    document.body,
  );
}
