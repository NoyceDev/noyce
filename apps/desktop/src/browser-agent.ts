/**
 * Page side of agent browser control (A11): finding elements, refusing credential and payment
 * fields, and the small DOM steps that trusted input events cannot do (select, scroll). The
 * daemon has already checked every argument; this module runs in the page's isolated world, so
 * page scripts cannot see or change it.
 */

/** Isolated world the agent scripts run in, apart from the page and from Annotate. */
export const AGENT_WORLD = 1078;

/** An agent job as the daemon queued it. */
export interface AgentJob {
  action: string;
  target?: { ref?: string; selector?: string };
  text?: string;
  submit?: boolean;
  key?: string;
  direction?: string;
  value?: string;
  full_page?: boolean;
  timeout_ms?: number;
  width?: number;
  height?: number;
  reset?: boolean;
}

export interface Size { width: number; height: number }

/**
 * Electron device emulation that shows a page at `want` CSS pixels inside a pane of `pane` pixels:
 * the page lays out at the asked size and is scaled down to fit when the pane is smaller, so a
 * phone or wide layout can be checked without the person dragging the pane.
 */
export function viewportEmulation(pane: Size, want: Size) {
  const fit = Math.min(1, pane.width / want.width, pane.height / want.height);
  return {
    screenPosition: (want.width < 768 ? 'mobile' : 'desktop') as 'mobile' | 'desktop',
    screenSize: want,
    viewSize: want,
    viewPosition: { x: 0, y: 0 },
    deviceScaleFactor: 0,
    scale: Math.max(0.1, Math.round(fit * 1000) / 1000),
  };
}

/** Why typing into a field was refused. Agents are told to hand these fields to the user. */
export const SENSITIVE_FIELD = 'Noyce does not let agents type into payment, bank or verification-code fields. Ask the user to fill in this field themselves, then continue.';

/**
 * Source of `sensitive(el)`, shared by the page script and the tests: true for card,
 * bank and one-time-code fields, and for anything inside a frame (payment forms live in frames).
 */
export const SENSITIVE_SOURCE = String.raw`function sensitive(el) {
  if (!el) return false;
  const tag = String(el.tagName || '').toLowerCase();
  if (tag === 'iframe' || tag === 'frame' || tag === 'object' || tag === 'embed') return true;
  const type = String(el.type || el.getAttribute?.('type') || '').toLowerCase();
  const auto = String(el.getAttribute?.('autocomplete') || '').toLowerCase();
  if (/(^|\s)(one-time-code|cc-[a-z-]+|transaction-[a-z]+)(\s|$)/.test(auto)) return true;
  const labels = [];
  for (const label of el.labels || []) labels.push(label.textContent || '');
  const words = [el.name, el.id, el.getAttribute?.('aria-label'), el.getAttribute?.('placeholder'), el.getAttribute?.('data-testid'), ...labels]
    .map((part) => String(part || '')).join(' ').toLowerCase();
  return /passcode|card.?(num|no\b|number|holder)|credit.?card|\bcc.?(num|number|cvc|csc|exp)|\bcvv|\bcvc|\bcsc\b|security.?code|expir|\biban\b|sort.?code|routing.?num|account.?num|\bpin\b|\botp\b|one.?time|verification.?code|\b2fa\b|\bmfa\b|\bssn\b|social.?security/.test(words);
}`;

const PRELUDE = `${SENSITIVE_SOURCE}
function find(target) {
  if (!target) return null;
  try {
    return target.ref ? document.querySelector('[data-noyce-ref="' + target.ref + '"]') : document.querySelector(target.selector);
  } catch { return null; }
}
function visible(el) {
  const rect = el.getBoundingClientRect();
  const style = getComputedStyle(el);
  return rect.width > 0 && rect.height > 0 && style.visibility !== 'hidden' && style.display !== 'none';
}
function name(el) {
  const label = el.labels && el.labels[0] ? el.labels[0].textContent : '';
  return String(el.getAttribute('aria-label') || label || el.getAttribute('placeholder') || el.getAttribute('title') || el.getAttribute('alt') || el.innerText || el.value || '').replace(/\\s+/g, ' ').trim().slice(0, 120);
}
function rect(el) {
  const r = el.getBoundingClientRect();
  return { x: r.x, y: r.y, width: r.width, height: r.height };
}`;

/** The script for one page step. It returns a JSON-safe object, with `error` when it failed. */
export function agentScript(step: 'snapshot' | 'locate' | 'focus' | 'select' | 'scroll' | 'present' | 'active', job: AgentJob): string {
  const args = JSON.stringify({ target: job.target ?? null, value: job.value ?? '', direction: job.direction ?? '', text: job.text ?? '' });
  const missing = JSON.stringify('Could not find the element. Take a new snapshot and use one of its refs, or check the CSS selector.');
  const body: Record<typeof step, string> = {
    snapshot: `
      for (const old of document.querySelectorAll('[data-noyce-ref]')) old.removeAttribute('data-noyce-ref');
      const found = document.querySelectorAll('a[href],button,input,select,textarea,summary,[contenteditable=""],[contenteditable="true"],[role=button],[role=link],[role=checkbox],[role=radio],[role=tab],[role=menuitem],[role=option],[role=switch],[role=combobox],[role=textbox],iframe');
      const elements = [];
      let n = 0;
      for (const el of found) {
        if (elements.length >= 300) break;
        if (!visible(el) || el.closest('[aria-hidden="true"]')) continue;
        const ref = 'e' + (++n);
        el.setAttribute('data-noyce-ref', ref);
        const item = { ref, tag: el.tagName.toLowerCase(), name: name(el) };
        const role = el.getAttribute('role'); if (role) item.role = role;
        if (el.type && el.tagName !== 'BUTTON') item.type = String(el.type);
        if (sensitive(el)) item.sensitive = true;
        if (String(el.type).toLowerCase() === 'password') item.secret = true;
        if (!item.sensitive && !item.secret && 'value' in el && el.tagName !== 'BUTTON' && el.value) item.value = String(el.value).slice(0, 200);
        if (el.disabled) item.disabled = true;
        if (el.checked) item.checked = true;
        if (el.tagName === 'A') item.href = String(el.href).slice(0, 300);
        if (el.tagName === 'SELECT') item.options = [...el.options].slice(0, 30).map((o) => o.label || o.value);
        elements.push(item);
      }
      return { title: document.title.slice(0, 300), elements, truncated: found.length > elements.length && elements.length >= 300 };`,
    locate: `
      const el = find(a.target);
      if (!el) return { error: ${missing} };
      el.scrollIntoView({ block: 'center', inline: 'center' });
      const r = rect(el);
      const x = r.x + r.width / 2, y = r.y + r.height / 2;
      const top = document.elementFromPoint(x, y);
      const result = { x, y, rect: r, viewport: { width: innerWidth, height: innerHeight }, element: { tag: el.tagName.toLowerCase(), name: name(el) } };
      if (el.disabled) result.disabled = true;
      if (top && top !== el && !el.contains(top)) result.covered_by = top.tagName.toLowerCase();
      return result;`,
    focus: `
      const el = find(a.target);
      if (!el) return { error: ${missing} };
      if (sensitive(el)) return { error: ${JSON.stringify(SENSITIVE_FIELD)}, sensitive: true };
      const editable = el.isContentEditable || el.tagName === 'TEXTAREA' || (el.tagName === 'INPUT' && !/^(button|submit|reset|checkbox|radio|file|image|range|color|hidden)$/i.test(el.type));
      if (!editable) return { error: 'Could not type because the element is not a text field. Take a snapshot and pick an input, text area or editable element.' };
      if (el.disabled || el.readOnly) return { error: 'Could not type because the field is disabled or read-only.' };
      el.scrollIntoView({ block: 'center' });
      el.focus();
      if (document.activeElement !== el) return { error: 'Could not type because the field did not take focus. Click it first, then type.' };
      if (el.isContentEditable) { const range = document.createRange(); range.selectNodeContents(el); const s = getSelection(); s.removeAllRanges(); s.addRange(range); }
      else el.select();
      return { element: { tag: el.tagName.toLowerCase(), name: name(el) }, secret: String(el.type).toLowerCase() === 'password' };`,
    active: `
      const el = document.activeElement;
      return { sensitive: sensitive(el) };`,
    select: `
      const el = find(a.target);
      if (!el) return { error: ${missing} };
      if (el.tagName !== 'SELECT') return { error: 'Could not select because the element is not a drop-down list. Use click for custom menus.' };
      if (sensitive(el)) return { error: ${JSON.stringify(SENSITIVE_FIELD)}, sensitive: true };
      const option = [...el.options].find((o) => o.value === a.value) || [...el.options].find((o) => o.label.trim() === a.value.trim());
      if (!option) return { error: 'Could not select because no option has that value or label. Take a snapshot to see the options.' };
      el.value = option.value;
      el.dispatchEvent(new Event('input', { bubbles: true }));
      el.dispatchEvent(new Event('change', { bubbles: true }));
      return { element: { tag: 'select', name: name(el) }, selected: option.label || option.value };`,
    scroll: `
      if (a.target) {
        const el = find(a.target);
        if (!el) return { error: ${missing} };
        el.scrollIntoView({ block: 'center' });
      } else if (a.direction === 'top') scrollTo(0, 0);
      else if (a.direction === 'bottom') scrollTo(0, document.documentElement.scrollHeight);
      else scrollBy(0, (a.direction === 'up' ? -0.8 : 0.8) * innerHeight);
      return { scroll_y: Math.round(scrollY), page_height: document.documentElement.scrollHeight, viewport_height: innerHeight };`,
    present: `
      if (a.target) { const el = find(a.target); return { found: !!el && visible(el) }; }
      return { found: (document.body ? document.body.innerText : '').includes(a.text) };`,
  };
  return `(() => { ${PRELUDE}\nconst a = ${args};\ntry {${body[step]}\n} catch (e) { return { error: 'The page did not respond to the agent action. Wait for it to load and retry.' }; } })()`;
}

/** Electron key codes for the keys the daemon allows. */
export function keyInput(key: string): { keyCode: string; modifiers: Array<'shift'> } | null {
  if (key === 'Shift+Tab') return { keyCode: 'Tab', modifiers: ['shift'] };
  const codes: Record<string, string> = {
    Enter: 'Enter', Tab: 'Tab', Escape: 'Escape', Backspace: 'Backspace', Delete: 'Delete', Space: 'Space',
    ArrowUp: 'Up', ArrowDown: 'Down', ArrowLeft: 'Left', ArrowRight: 'Right', Home: 'Home', End: 'End', PageUp: 'PageUp', PageDown: 'PageDown',
  };
  return codes[key] ? { keyCode: codes[key], modifiers: [] } : null;
}

/** Recent console errors and failed loads of one tab, newest last, at most 50. */
export class PageLog {
  private entries: Array<{ kind: 'console' | 'network'; message: string; source?: string; time: string }> = [];

  add(kind: 'console' | 'network', message: string, source?: string): void {
    this.entries.push({ kind, message: message.slice(0, 1000), ...(source ? { source: source.slice(0, 300) } : {}), time: new Date().toISOString() });
    if (this.entries.length > 50) this.entries.shift();
  }

  list(): Array<{ kind: string; message: string; source?: string; time: string }> {
    return [...this.entries];
  }
}

/** Outline shown on the page itself while an agent acts on it. */
export const CONTROL_CSS = 'html { outline: 3px solid #e8772e !important; outline-offset: -3px !important; }';
