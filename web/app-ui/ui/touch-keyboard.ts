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
