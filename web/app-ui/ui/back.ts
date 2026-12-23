// Swiping back in the Android app. The app asks the page first: what is on top closes, and only
// when nothing is left to close does it leave the screen. What can be left by going back marks the
// control that does it with `data-back`; everything else that opens closes with Escape already.

const OPEN = 'dialog[open], [aria-modal="true"], :popover-open, [data-popover], .menu, details.folder-menu[open], details.add-pane[open], details.workspace-tool-controls[open], details.chat-approval-settings[open], .jake-find';

const seen = (selector: string, within: ParentNode = document) =>
  [...within.querySelectorAll<HTMLElement>(selector)].filter((it) => it.checkVisibility({ visibilityProperty: true })).at(-1);

/** What did not close last time. It must not hold the person here for good. */
let stuck: Element | undefined;

/** Closes what is on top. False when there is nothing to close. */
export function closeTop(): boolean {
  const top = seen(OPEN);
  const control = seen('[data-back]', top);
  if (control) { control.click(); return true; }
  if (!top || top === stuck) { stuck = undefined; return false; }
  const focused = document.activeElement;
  const escape = new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true });
  (focused && top.contains(focused) ? focused : top).dispatchEvent(escape);
  if (top.matches(':popover-open')) top.hidePopover();
  if (top instanceof HTMLDialogElement && top.open && top.dispatchEvent(new Event('cancel', { cancelable: true }))) top.close();
  stuck = escape.defaultPrevented ? undefined : top;
  return true;
}
