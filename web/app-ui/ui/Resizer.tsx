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
export function Resizer({ width, onChange, side, label }: { width: number; onChange: (w: number) => void; side: 'left' | 'right'; label: string }) {
  const start = useRef<{ x: number; w: number } | null>(null);
  const [dragging, setDragging] = useState(false);
  const sign = side === 'left' ? 1 : -1;

  const move = useCallback((e: PointerEvent) => {
    if (start.current) onChange(start.current.w + sign * (e.clientX - start.current.x));
  }, [onChange, sign]);
  const end = useCallback(() => {
    start.current = null;
    setDragging(false);
    document.body.style.cursor = '';
    window.removeEventListener('pointermove', move);
    window.removeEventListener('pointerup', end);
  }, [move]);

  return (
    <button
      type="button"
      className={`resizer${dragging ? ' dragging' : ''}`}
      role="separator"
      aria-orientation="vertical"
      aria-label={label}
      aria-valuenow={Math.round(width)}
      onPointerDown={(e) => {
        start.current = { x: e.clientX, w: width };
        setDragging(true);
        document.body.style.cursor = 'col-resize';
        window.addEventListener('pointermove', move);
        window.addEventListener('pointerup', end);
      }}
      onKeyDown={(e) => {
        if (e.key === 'ArrowLeft') onChange(width - 16 * sign);
        if (e.key === 'ArrowRight') onChange(width + 16 * sign);
      }}
    />
  );
}
