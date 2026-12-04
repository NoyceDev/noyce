// Drag (or arrow keys) to resize a pane. The width is remembered on this device.
import { useCallback, useEffect, useRef, useState } from 'react';

export function useStoredWidth(key: string, initial: number, min: number, max: number) {
  const clamp = (v: number) => Math.min(max, Math.max(min, v));
  const [width, setWidth] = useState(() => {
    try {
      const saved = Number(localStorage.getItem(key));
      return saved ? clamp(saved) : initial;
    } catch {
      return initial;
    }
  });
  useEffect(() => {
    try {
      localStorage.setItem(key, String(width));
    } catch {
      /* storage unavailable: the width lasts for this visit */
    }
  }, [key, width]);
  return [width, (v: number) => setWidth(clamp(v))] as const;
}

/** `side` is where the pane sits: dragging away from it grows the pane. */
export function Resizer({ width, onChange, side, label, className = '' }: { width: number; onChange: (w: number) => void; side: 'left' | 'right' | 'top' | 'bottom'; label: string; className?: string }) {
  const start = useRef<{ position: number; w: number } | null>(null);
  const [dragging, setDragging] = useState(false);
  const horizontal = side === 'top' || side === 'bottom';
  const sign = side === 'left' || side === 'top' ? 1 : -1;

  const latest = useRef({ onChange, sign, horizontal });
  latest.current = { onChange, sign, horizontal };
  // One width update per frame, however fast the pointer events come.
  const frame = useRef(0);
  const pending = useRef<number | null>(null);
  const move = useCallback((e: PointerEvent) => {
    const { sign, horizontal } = latest.current;
    if (!start.current) return;
    pending.current = start.current.w + sign * ((horizontal ? e.clientY : e.clientX) - start.current.position);
    if (frame.current) return;
    frame.current = requestAnimationFrame(() => {
      frame.current = 0;
      if (pending.current != null) latest.current.onChange(pending.current);
      pending.current = null;
    });
  }, []);
  const end = useCallback(() => {
    if (frame.current) cancelAnimationFrame(frame.current);
    frame.current = 0;
    if (pending.current != null) latest.current.onChange(pending.current);
    pending.current = null;
    start.current = null;
    setDragging(false);
    document.body.style.cursor = '';
    // Size animations (sidebar collapse, panes) stay off while dragging so the frame and its contents move together.
    delete document.documentElement.dataset.resizing;
    window.removeEventListener('pointermove', move);
    window.removeEventListener('pointerup', end);
    window.removeEventListener('pointercancel', end);
  }, [move]);

  useEffect(() => () => {
    window.removeEventListener('pointermove', move);
    window.removeEventListener('pointerup', end);
    window.removeEventListener('pointercancel', end);
    if (frame.current) cancelAnimationFrame(frame.current);
    if (start.current) { document.body.style.cursor = ''; delete document.documentElement.dataset.resizing; }
  }, [move, end]);
  return (
    <button
      type="button"
      className={`resizer ${className}${dragging ? ' dragging' : ''}`}
      role="separator"
      aria-orientation={horizontal ? 'horizontal' : 'vertical'}
      aria-label={label}
      aria-valuenow={Math.round(width)}
      onPointerDown={(e) => {
        if (e.button !== 0) return;
        e.preventDefault();
        start.current = { position: horizontal ? e.clientY : e.clientX, w: width };
        setDragging(true);
        document.body.style.cursor = horizontal ? 'row-resize' : 'col-resize';
        document.documentElement.dataset.resizing = 'true';
        window.addEventListener('pointermove', move);
        window.addEventListener('pointerup', end);
        window.addEventListener('pointercancel', end);
      }}
      onKeyDown={(e) => {
        const previous = horizontal ? 'ArrowUp' : 'ArrowLeft';
        const next = horizontal ? 'ArrowDown' : 'ArrowRight';
        if (e.key !== previous && e.key !== next) return;
        e.preventDefault();
        onChange(width + (e.key === previous ? -16 : 16) * sign);
      }}
    />
  );
}
