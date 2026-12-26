import type { useTransientNotice } from './live';
import { Icon } from './Icon';

/** What [`useTransientNotice`] holds, floating over the page: a confirmation goes away by itself,
    one with a button stays longer, a problem stays until it is dismissed. */
export function Toast({ of: [text, show, fading, action, problem] }: { of: ReturnType<typeof useTransientNotice> }) {
  if (!text) return null;
  return (
    <p className={`transient-notice chat-toast${problem ? ' notice' : ''}`} data-fading={fading || undefined} role={problem ? 'alert' : 'status'}>
      <span className="grow">{text}</span>
      {action && <button type="button" className="btn sm" onClick={() => { show(''); action.run(); }}>{action.label}</button>}
      {problem && <button type="button" className="icon-btn chat-toast-close" aria-label="Dismiss" onClick={() => show('')}><Icon name="close" size={14} /></button>}
    </p>
  );
}

/** Whether a message that may be either tells of a failure or refusal. */
export function toastIsProblem(text: string): boolean {
  return /\b(could not|cannot|can't|failed|not confirmed|refused|nowhere)\b/i.test(text);
}
