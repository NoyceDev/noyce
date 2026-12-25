// The small toolbar over text selected in a chat's history or in an open file: Ask in side chat
// and Quote. It shows once the selection is made (not while dragging), sits just above it inside the
// viewport, and goes away on Escape, when the selection is cleared, or when it scrolls out of
// view. Two shortcuts (shortcuts.ts: Ctrl+L and Ctrl+Shift+L unless changed) quote and ask while
// history text is selected.

import { Fragment, type RefObject, useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { Icon } from './Icon';
import { selectedText } from './rich-draw';
import { ariaKeys, keyLabel, keysOf, shortcutFor, useOverrides } from './shortcuts';
import { NOT_HISTORY, toolbarPosition, type Rect, type SelectionAction } from './side-chat';

export type Picked = { text: string; rect: Rect; /** Lets go of a selection this page does not hold, such as one inside a frame. */ clear?: () => void };

/** Where a floating bar goes so an open dialog's focus trap and stacking keep it. */
export const layerOf = (el: Element | null): Element => el?.closest('.lightbox, .modal-backdrop') ?? document.body;

const element = (node: Node | null): Element | null => (node instanceof Element ? node : node?.parentElement ?? null);

/** The selection inside `root`'s chat history, or null (none, elsewhere, or scrolled out of view). */
function pickedIn(root: HTMLElement | null): Picked | null {
  const selection = typeof window === 'undefined' ? null : window.getSelection();
  if (!root || !selection || selection.isCollapsed || selection.rangeCount === 0) return null;
  const range = selection.getRangeAt(0);
  if (!root.contains(range.commonAncestorContainer)) return null;
  if ([selection.anchorNode, selection.focusNode].some((node) => element(node)?.closest(NOT_HISTORY))) return null;
  const text = selectedText(selection);
  if (!text.trim()) return null;
  const r = range.getBoundingClientRect();
  const box = root.getBoundingClientRect();
  if (r.bottom <= box.top || r.top >= box.bottom || (r.width === 0 && r.height === 0)) return null;
  return { text, rect: { left: r.left, right: r.right, top: Math.max(r.top, box.top), bottom: Math.min(r.bottom, box.bottom) } };
}

export function SelectionToolbar({ scroller, quoteBlocked, onQuote, onSide, onNotice, pick = pickedIn }: {
  /** The chat's scrolling history, or the open file. */
  scroller: RefObject<HTMLElement | null>;
  /** Reads what is selected in there. A file adds its path and lines (SendToAgent.tsx). */
  pick?: (root: HTMLElement | null) => Picked | null;
  /** Why this chat cannot take a quote (no message box), or null when it can. */
  quoteBlocked: string | null;
  onQuote: (text: string) => void;
  /** Left out where no side chat can start, such as before a chat exists. */
  onSide?: (text: string) => void;
  /** Shows a short message, e.g. why Quote is not available here. */
  onNotice: (message: string) => void;
}) {
  const [picked, setPicked] = useState<Picked | null>(null);
  const [pos, setPos] = useState<{ left: number; top: number; placement: 'above' | 'below' } | null>(null);
  const bar = useRef<HTMLDivElement>(null);
  const read = useRef(pick);
  read.current = pick;
  const dragging = useRef(false);
  // Escape hides the toolbar for this selection; a new selection brings it back.
  const dismissed = useRef<string | null>(null);
  const latest = useRef({ quoteBlocked, onQuote, onSide, onNotice });
  latest.current = { quoteBlocked, onQuote, onSide, onNotice };

  const update = useCallback(() => {
    if (dragging.current) { setPicked(null); return; }
    const next = read.current(scroller.current);
    if (!next) dismissed.current = null;
    setPicked(next && dismissed.current !== next.text ? next : null);
  }, [scroller]);

  const run = useCallback((action: SelectionAction, text: string) => {
    const { quoteBlocked: blocked, onQuote: quote, onSide: side, onNotice: notice } = latest.current;
    if (action === 'quote' && blocked) { notice(blocked); return; }
    if (action === 'side' && !side) return;
    read.current(scroller.current)?.clear?.();
    window.getSelection()?.removeAllRanges();
    setPicked(null);
    if (action === 'quote') quote(text); else side?.(text);
  }, [scroller]);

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
      const action = shortcutFor(event, ['quote', 'side']);
      if (action) {
        const now = read.current(scroller.current);
        if (!now) return;
        event.preventDefault();
        event.stopPropagation();
        run(action, now.text);
        return;
      }
      const shown = read.current(scroller.current);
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
    // Captured: an open file scrolls in a box of its own inside the root.
    root?.addEventListener('scroll', soon, { passive: true, capture: true });
    window.addEventListener('pointerup', up);
    window.addEventListener('pointercancel', up);
    window.addEventListener('resize', soon);
    window.addEventListener('keydown', key, true);
    return () => {
      cancelAnimationFrame(frame);
      document.removeEventListener('selectionchange', soon);
      root?.removeEventListener('pointerdown', down);
      root?.removeEventListener('scroll', soon, true);
      window.removeEventListener('pointerup', up);
      window.removeEventListener('pointercancel', up);
      window.removeEventListener('resize', soon);
      window.removeEventListener('keydown', key, true);
    };
  }, [scroller, update, run]);

  useLayoutEffect(() => {
    if (!picked || !bar.current) { setPos(null); return; }
    const touch = typeof matchMedia === 'function' && matchMedia('(pointer: coarse)').matches;
    const size = { width: bar.current.offsetWidth, height: bar.current.offsetHeight };
    const next = toolbarPosition(picked.rect, size, { width: window.innerWidth, height: window.innerHeight }, { touch });
    // It stays over what it belongs to: text at the left edge of a file must not put it on the side bar.
    const own = scroller.current?.getBoundingClientRect();
    const left = own && own.width > size.width + 16 ? Math.round(Math.min(Math.max(next.left, own.left + 8), own.right - size.width - 8)) : next.left;
    setPos({ ...next, left });
  }, [picked, quoteBlocked]);

  const overrides = useOverrides();
  if (!picked || typeof document === 'undefined' || (quoteBlocked && !onSide)) return null;
  const hint = (id: SelectionAction) => {
    const keys = keysOf(id, overrides);
    return keys ? { label: keyLabel(keys), aria: ariaKeys(keys) } : undefined;
  };
  const side = hint('side');
  const quote = hint('quote');
  return createPortal(
    <SelectionBar bar={bar} label="Selected text" pos={pos} onEscape={() => { dismissed.current = picked.text; setPicked(null); }} actions={[
      ...(onSide ? [{ icon: 'chats', label: 'Ask in side chat', title: side ? `Ask about this in a side chat (${side.label})` : 'Ask about this in a side chat', shortcut: side, run: () => run('side', picked.text) }] : []),
      ...(quoteBlocked ? [] : [{ icon: 'quote', label: 'Quote', title: quote ? `Quote in the message box (${quote.label})` : 'Quote in the message box', shortcut: quote, run: () => run('quote', picked.text) }]),
    ]} />,
    layerOf(scroller.current),
  );
}

type BarAction = { icon: string; label: string; title: string; shortcut?: { label: string; aria: string }; run: () => void };

/** The bar itself, for selected text and for an area of a picture. */
export function SelectionBar({ bar, label, pos, actions, onEscape }: {
  bar: RefObject<HTMLDivElement | null>;
  label: string;
  pos: { left: number; top: number; placement: 'above' | 'below' } | null;
  actions: BarAction[];
  onEscape: () => void;
}) {
  const arrows = (event: React.KeyboardEvent) => {
    const buttons = Array.from(bar.current?.querySelectorAll('button') ?? []);
    const at = buttons.indexOf(document.activeElement as HTMLButtonElement);
    if ((event.key === 'ArrowRight' || event.key === 'ArrowLeft') && at >= 0) {
      event.preventDefault();
      event.stopPropagation();
      buttons[(at + (event.key === 'ArrowRight' ? 1 : buttons.length - 1)) % buttons.length]?.focus();
    } else if (event.key === 'Escape') {
      event.stopPropagation();
      onEscape();
    }
  };
  return (
    <div ref={bar} className="side-toolbar" role="toolbar" aria-label={label} aria-orientation="horizontal" data-placement={pos?.placement}
      style={{ left: pos?.left ?? 0, top: pos?.top ?? 0, visibility: pos ? 'visible' : 'hidden' }} onKeyDown={arrows}>
      {actions.map((action, i) => (
        <Fragment key={action.label}>
          {i > 0 && <span className="side-toolbar-divider" aria-hidden="true" />}
          <button type="button" className="side-toolbar-btn" aria-keyshortcuts={action.shortcut?.aria} title={action.title}
            onMouseDown={(event) => event.preventDefault()} onClick={action.run}>
            <Icon name={action.icon} size={15} /><span>{action.label}</span>{action.shortcut && <kbd className="side-toolbar-key" aria-hidden="true">{action.shortcut.label}</kbd>}
          </button>
        </Fragment>
      ))}
    </div>
  );
}
