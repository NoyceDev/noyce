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
  const move = useCallback((e: PointerEvent) => {
    const { onChange, sign, horizontal } = latest.current;
    if (start.current) onChange(start.current.w + sign * ((horizontal ? e.clientY : e.clientX) - start.current.position));
  }, []);
  const end = useCallback(() => {
    start.current = null;
    setDragging(false);
    document.body.style.cursor = '';
    window.removeEventListener('pointermove', move);
    window.removeEventListener('pointerup', end);
    window.removeEventListener('pointercancel', end);
  }, [move]);

  useEffect(() => () => {
    window.removeEventListener('pointermove', move);
    window.removeEventListener('pointerup', end);
    window.removeEventListener('pointercancel', end);
    if (start.current) document.body.style.cursor = '';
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
