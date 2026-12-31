import { type RefObject, useEffect, useState } from 'react';
import { Icon } from './Icon';

/** The way back to the newest message for somebody who scrolled up. Stands right below `scroller` in the page. */
export function ToLatest({ scroller, following, onLeave, label = 'Go to the latest message' }: { label?: string; scroller: RefObject<HTMLElement | null>; following: RefObject<boolean>; /** The newest messages are not loaded in what is shown: this brings them back. */ onLeave?: () => void }) {
  const [away, setAway] = useState(false);
  useEffect(() => {
    const el = scroller.current;
    if (!el) return undefined;
    const look = () => setAway(el.scrollHeight - el.scrollTop - el.clientHeight >= 80);
    look();
    el.addEventListener('scroll', look, { passive: true });
    const grown = new ResizeObserver(look);
    grown.observe(el);
    if (el.firstElementChild) grown.observe(el.firstElementChild);
    return () => { el.removeEventListener('scroll', look); grown.disconnect(); };
  }, [scroller]);
  if (!away && !onLeave) return null;
  return (
    <div className="to-latest">
      <button type="button" aria-label={label} onClick={() => {
        if (onLeave) { onLeave(); return; }
        const el = scroller.current;
        if (!el) return;
        following.current = true;
        el.scrollTop = el.scrollHeight;
      }}><Icon name="chevronDown" size={14} />Latest</button>
    </div>
  );
}
