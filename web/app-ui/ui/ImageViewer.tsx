// An image you can look at properly: it fills the pane, zooms with the wheel or a pinch around
// the point you aim at, pans by dragging, jumps between "fit" and actual size on double-click, and
// has buttons and keys for the same. Nothing here uploads or stores the picture.
import { useCallback, useEffect, useRef, useState } from 'react';
import { Icon } from './Icon';
import { AreaPicker, useCanSendArea } from './SendToAgent';
import { LoadError, SkImage, SlowNotice, useSlowLoading } from './Skeleton';

const MIN_SCALE = 0.02;
const MAX_SCALE = 32;
const clamp = (v: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, v));

/** With `onPrev`/`onNext` the viewer steps through a group: Left and Right (while the picture is
 * fitted), Page Up and Page Down, the toolbar buttons or a swipe. `position` reads like "3 of 8". */
export function ImageViewer({ src, alt, path = alt, place, position, onPrev, onNext, onEscape, autoFocus = false }: { src: string; alt: string; /** The picture's path, said to the agent with an area of it. */ path?: string; /** Where in a video this picture is. */ place?: string; position?: string; onPrev?: () => void; onNext?: () => void; onEscape?: () => void; autoFocus?: boolean }) {
  const stage = useRef<HTMLDivElement>(null);
  // Load results are tied to the src they belong to, so a reset for a new picture can never
  // erase the result of one that already finished loading (small data URLs load before effects run).
  const [loaded, setLoaded] = useState<{ src: string; w: number; h: number } | null>(null);
  const [failedSrc, setFailedSrc] = useState('');
  const [retryKey, setRetryKey] = useState(0);
  const natural = loaded?.src === src ? loaded : null;
  const failed = failedSrc === src;
  const slow = useSlowLoading(!natural && !failed);
  const [box, setBox] = useState({ w: 0, h: 0 });
  // `chosen` is the zoom you picked (1 = actual size); null means "fit", which follows the pane's size.
  // `offset` is the pan in screen pixels.
  const [chosen, setChosen] = useState<number | null>(null);
  const [offset, setOffset] = useState({ x: 0, y: 0 });
  const scaleRef = useRef(1);
  const offsetRef = useRef({ x: 0, y: 0 });
  const pointers = useRef(new Map<number, { x: number; y: number }>());
  const gesture = useRef<{ dist: number; zoom: number } | null>(null);
  const swipe = useRef<{ x: number; y: number } | null>(null);
  const browsing = Boolean(onPrev && onNext);
  const canSend = useCanSendArea();
  const image = useRef<HTMLImageElement>(null);
  const [selecting, setSelecting] = useState(false);
  const selected = () => { setSelecting(false); stage.current?.focus({ preventScroll: true }); };
  useEffect(() => { if (autoFocus) stage.current?.focus({ preventScroll: true }); }, [autoFocus]);
  const apply = useCallback((nextChosen: number | null, nextOffset: { x: number; y: number }) => {
    offsetRef.current = nextOffset;
    setChosen(nextChosen);
    setOffset(nextOffset);
  }, []);

  useEffect(() => { apply(null, { x: 0, y: 0 }); setSelecting(false); }, [src, apply]);
  useEffect(() => {
    const el = stage.current;
    if (!el) return;
    const measure = () => setBox({ w: el.clientWidth, h: el.clientHeight });
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(el);
    return () => observer.disconnect();
  }, []);

  const fit = natural && box.w && box.h ? Math.min((box.w - 24) / natural.w, (box.h - 24) / natural.h) : 1;
  const scale = chosen ?? fit;
  scaleRef.current = scale;

  /** Zooms to the scale `next`, keeping the point under (cx, cy) (relative to the pane's center) where it is. */
  const zoomAt = useCallback((next: number, cx = 0, cy = 0) => {
    const target = Math.min(MAX_SCALE, Math.max(MIN_SCALE, next));
    const ratio = target / scaleRef.current;
    const o = offsetRef.current;
    apply(target, { x: cx - (cx - o.x) * ratio, y: cy - (cy - o.y) * ratio });
  }, [apply]);
  const reset = () => apply(null, { x: 0, y: 0 });
  const actualSize = () => apply(1, { x: 0, y: 0 });
  const panBy = (dx: number, dy: number) => apply(chosen, { x: offsetRef.current.x + dx, y: offsetRef.current.y + dy });

  // The wheel zooms. It needs a non-passive listener so the page behind does not scroll.
  useEffect(() => {
    const el = stage.current;
    if (!el) return;
    const onWheel = (e: WheelEvent) => {
      e.preventDefault();
      const rect = el.getBoundingClientRect();
      zoomAt(scaleRef.current * Math.exp(-e.deltaY * (e.ctrlKey ? 0.01 : 0.0016)), e.clientX - rect.left - rect.width / 2, e.clientY - rect.top - rect.height / 2);
    };
    el.addEventListener('wheel', onWheel, { passive: false });
    return () => el.removeEventListener('wheel', onWheel);
  }, [zoomAt]);
  const onPointerDown = (e: React.PointerEvent) => {
    stage.current?.setPointerCapture(e.pointerId);
    pointers.current.set(e.pointerId, { x: e.clientX, y: e.clientY });
    swipe.current = pointers.current.size === 1 && chosen === null ? { x: e.clientX, y: e.clientY } : null;
    if (pointers.current.size === 2) {
      const [a, b] = [...pointers.current.values()];
      gesture.current = { dist: Math.hypot(a.x - b.x, a.y - b.y) || 1, zoom: scaleRef.current };
    }
  };
  const onPointerMove = (e: React.PointerEvent) => {
    const previous = pointers.current.get(e.pointerId);
    if (!previous) return;
    pointers.current.set(e.pointerId, { x: e.clientX, y: e.clientY });
    if (pointers.current.size === 2 && gesture.current) {
      const [a, b] = [...pointers.current.values()];
      const rect = stage.current!.getBoundingClientRect();
      zoomAt(gesture.current.zoom * (Math.hypot(a.x - b.x, a.y - b.y) / gesture.current.dist), (a.x + b.x) / 2 - rect.left - rect.width / 2, (a.y + b.y) / 2 - rect.top - rect.height / 2);
    } else if (pointers.current.size === 1) {
      panBy(e.clientX - previous.x, e.clientY - previous.y);
    }
  };
  const onPointerUp = (e: React.PointerEvent) => {
    pointers.current.delete(e.pointerId);
    // A sideways swipe on a fitted picture goes to the previous or next one.
    const start = swipe.current;
    swipe.current = null;
    if (start && browsing && e.type === 'pointerup' && pointers.current.size === 0) {
      const dx = e.clientX - start.x;
      if (Math.abs(dx) > 60 && Math.abs(dx) > Math.abs(e.clientY - start.y) * 1.5) {
        apply(null, { x: 0, y: 0 });
        if (dx < 0) onNext?.(); else onPrev?.();
        return;
      }
    }
    if (pointers.current.size < 2) gesture.current = null;
  };
  const onDoubleClick = (e: React.MouseEvent) => {
    const rect = stage.current!.getBoundingClientRect();
    // From "fit" jump in (to actual size, or twice "fit" for a small picture); from anywhere else, back to "fit".
    if (chosen === null) zoomAt(fit < 0.9 ? 1 : fit * 2, e.clientX - rect.left - rect.width / 2, e.clientY - rect.top - rect.height / 2);
    else reset();
  };
  const onKeyDown = (e: React.KeyboardEvent) => {
    const step = 60;
    if (e.key === 'Escape' && onEscape) onEscape();
    else if (browsing && (e.key === 'PageUp' || (e.key === 'ArrowLeft' && chosen === null))) onPrev?.();
    else if (browsing && (e.key === 'PageDown' || (e.key === 'ArrowRight' && chosen === null))) onNext?.();
    else if (e.key === '+' || e.key === '=') zoomAt(scaleRef.current * 1.25);
    else if (e.key === '-' || e.key === '_') zoomAt(scaleRef.current / 1.25);
    else if (e.key === '0') reset();
    else if (e.key === '1') actualSize();
    else if (e.key === 'ArrowLeft') panBy(step, 0);
    else if (e.key === 'ArrowRight') panBy(-step, 0);
    else if (e.key === 'ArrowUp') panBy(0, step);
    else if (e.key === 'ArrowDown') panBy(0, -step);
    else return;
    e.preventDefault();
  };

  const percent = Math.round(scale * 100);
  return (
    <div className="img-viewer">
      <div
        ref={stage}
        className="img-stage"
        tabIndex={0}
        role="group"
        aria-label={`${alt}${position ? `, ${position}` : ''}. Scroll or pinch to zoom, drag to move, double-click to zoom in or back to fit.${browsing ? ' Left and Right arrows or a swipe go to the previous or next image.' : ''}`}
        data-zoom={percent}
        onPointerDown={onPointerDown}
        onPointerMove={onPointerMove}
        onPointerUp={onPointerUp}
        onPointerCancel={onPointerUp}
        onDoubleClick={onDoubleClick}
        onKeyDown={onKeyDown}
      >
        {!natural && (
          <div className="ov-empty" style={{ position: 'relative', zIndex: 1 }}>
            {failed ? (
              <LoadError
                what="this image"
                reason="the browser could not display it (the file may be damaged, in an unsupported format, or blocked by the page security policy)"
                recovery="Choose Retry, and if it keeps failing, open the file in your IDE or re-attach it."
                onRetry={() => { setFailedSrc(''); setRetryKey((n) => n + 1); }}
                compact
              />
            ) : (
              <div className="sk-wrap" style={{ alignItems: 'center' }}>
                <SkImage w={160} h={120} />
                {slow && <SlowNotice what="this image" hint="It may be very large; you can also open it in your IDE." compact />}
              </div>
            )}
          </div>
        )}
        <img
          ref={image}
          key={`${src}:${retryKey}`}
          src={src}
          alt={alt}
          draggable={false}
          onLoad={(e) => setLoaded({ src, w: e.currentTarget.naturalWidth || 300, h: e.currentTarget.naturalHeight || 150 })}
          onError={() => setFailedSrc(src)}
          style={{ width: natural?.w, height: natural?.h, transform: `translate(-50%, -50%) translate(${offset.x}px, ${offset.y}px) scale(${scale})`, visibility: natural ? 'visible' : 'hidden' }}
        />
        {selecting && natural && <AreaPicker path={path} place={place} natural={natural} drawing={src.startsWith('data:image/svg')} picture={() => image.current} autoFocus onDone={selected}
          style={{ width: natural.w * scale, height: natural.h * scale, transform: `translate(-50%, -50%) translate(${offset.x}px, ${offset.y}px)` }} />}
      </div>
      {!(failed && !natural) && <div className="img-tools" role="toolbar" aria-label={browsing ? 'Images and zoom' : 'Zoom'}>
        {browsing && <>
          <button type="button" className="icon-btn" aria-label="Previous image" title="Previous image (Left)" onClick={onPrev}><Icon name="chevronLeft" size={16} /></button>
          <span className="img-percent img-position" aria-live="polite">{position}</span>
          <button type="button" className="icon-btn" aria-label="Next image" title="Next image (Right)" onClick={onNext}><Icon name="chevronRight" size={16} /></button>
          <span className="img-sep" aria-hidden="true" />
        </>}
        <button type="button" className="icon-btn" aria-label="Zoom out" title="Zoom out (-)" onClick={() => zoomAt(scaleRef.current / 1.25)}><Icon name="minus" size={16} /></button>
        <span className="img-percent" aria-live="polite">{percent}%</span>
        <button type="button" className="icon-btn" aria-label="Zoom in" title="Zoom in (+)" onClick={() => zoomAt(scaleRef.current * 1.25)}><Icon name="plus" size={16} /></button>
        <button type="button" className="img-chip" aria-label="Fit to pane" title="Fit to pane (0)" onClick={reset}>Fit</button>
        <button type="button" className="img-chip" aria-label="Actual size" title="Actual size (1)" onClick={actualSize}>1:1</button>
        {canSend && natural && <>
          <span className="img-sep" aria-hidden="true" />
          <button type="button" className="img-chip" aria-pressed={selecting} title="Select part of this picture and send it to the agent" onClick={() => setSelecting((on) => !on)}><Icon name="area" size={15} />Select area</button>
        </>}
      </div>}
    </div>
  );
}
