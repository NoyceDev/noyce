/**
 * The phone's keyboard is open while a text box has the focus. A tap on a button takes the focus
 * first, so the page grew back under the finger and the tap ended on whatever was there by then: it
 * took two taps to send. The buttons of a text box leave it the focus until the tap has done its
 * work, and what sends closes the keyboard.
 */

/** Buttons that send and are not the submit button of a form. */
const SENDS = '.send, .send-now-btn';
/** A text box and the buttons that are part of it. */
const BOX = 'form, .composer';

const touch = () => matchMedia('(pointer: coarse)').matches;
const field = () => document.activeElement?.closest<HTMLElement>('textarea, input') ?? null;

/** After a message was sent from `box`: the keyboard closes; without one the person types on. */
export function sentFrom(box: HTMLElement | null): void {
  if (touch()) box?.blur();
  else box?.focus();
}

export function installTouchKeyboard(): void {
  // After the handlers of the page, also those that end the event.
  const close = (box: HTMLElement | null) => window.setTimeout(() => { if (box && document.activeElement === box) box.blur(); });
  document.addEventListener('mousedown', (event) => {
    const button = event.target instanceof Element ? event.target.closest('button') : null;
    if (button && touch() && field()?.closest(BOX)?.contains(button)) event.preventDefault();
  }, true);
  document.addEventListener('click', (event) => {
    if (touch() && event.target instanceof Element && event.target.closest(SENDS)) close(field());
  }, true);
  document.addEventListener('submit', () => { if (touch()) close(field()); }, true);
}

const BOXES = '.composer-wrap, .chat-composer, .jake-write';
const LISTS = '.chat-scroll, .jake-thread';
/** Less than this is a browser bar that comes or goes, not a keyboard. */
const LEAST = 120;

/**
 * The Android app says that its keyboard starts to move, how far (up is positive) and for how long.
 * The page keeps its size while it moves, because a new size on every frame is slow: the message box
 * and the conversation are only drawn elsewhere. Opening, the new size comes at the end; closing, at
 * once. False when nothing here follows, and the app then only gives the new size.
 */
export function followKeyboard(): void {
  let box: HTMLElement | null = null;
  let running: Animation[] = [];
  let down: (() => void) | null = null;
  let tallest = 0;
  let width = 0;
  const settle = () => { for (const it of running) it.cancel(); running = []; };
  const move = (el: Element, from: number, to: number, ms: number, easing: string) => {
    if (from !== to) running.push(el.animate([{ transform: `translateY(${from}px)` }, { transform: `translateY(${to}px)` }], { duration: ms, easing, fill: 'forwards' }));
  };
  const tabs = () => document.querySelector<HTMLElement>('.app > .tabs')?.offsetHeight ?? 0;

  (window as { noyceKeyboard?: (by: number, ms: number, curve?: string) => boolean }).noyceKeyboard = (by, ms, curve = '') => {
    // An older Android System WebView does not know linear().
    const easing = CSS.supports('transition-timing-function', curve) ? curve : 'cubic-bezier(0.2, 0, 0, 1)';
    settle();
    down = null;
    if (by > 0) box = field()?.closest<HTMLElement>(BOXES) ?? null;
    if (!box?.isConnected) return false;
    const mine = box;
    const list = mine.parentElement?.querySelector<HTMLElement>(LISTS) ?? null;
    if (by > 0) {
      const up = Math.max(0, by - tabs());
      move(mine, 0, -up, ms, easing);
      if (list) {
        // What the list scrolls to when it is that much lower: only at its end does it follow.
        const text = list.scrollHeight > list.clientHeight ? list.scrollHeight : Math.max(0, ...[...list.children].map((it) => (it as HTMLElement).offsetTop + (it as HTMLElement).offsetHeight - list.offsetTop));
        const end = text - (list.clientHeight - up);
        if (list.scrollHeight - list.scrollTop - list.clientHeight < 80) for (const it of list.children) move(it, 0, -Math.max(0, end - list.scrollTop), ms, easing);
      }
      return true;
    }
    const was = { box: mine.getBoundingClientRect().bottom, top: list?.scrollTop ?? 0 };
    down = () => {
      move(mine, was.box - mine.getBoundingClientRect().bottom, 0, ms, easing);
      if (list) for (const it of list.children) move(it, Math.min(0, list.scrollTop - was.top), 0, ms, easing);
    };
    return true;
  };

  const resized = () => {
    settle();
    const now = window.visualViewport?.height ?? window.innerHeight;
    if (window.innerWidth !== width) { width = window.innerWidth; tallest = 0; }
    tallest = Math.max(tallest, now);
    // The tabs make room only once the keyboard is there: earlier, the box jumps by their height.
    document.documentElement.toggleAttribute('data-keyboard', touch() && tallest - now > LEAST);
    down?.();
    down = null;
  };
  resized();
  window.addEventListener('resize', resized);
  window.visualViewport?.addEventListener('resize', resized);
}
