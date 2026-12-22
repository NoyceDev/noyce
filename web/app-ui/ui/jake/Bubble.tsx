// One message in the conversation with Jake, and what can be done with it: answer it, react,
// copy it, share it. There is no way to share the conversation as a whole.
import { useEffect, useLayoutEffect, useMemo, useRef, useState, type PointerEvent, type ReactNode } from 'react';
import { JAKE_CHAT, type JakeMessage, type JakeQuote, type JakeRow } from '../../data/jake';
import type { Chat, Source } from '../../data/source';
import { Attachments, IMAGE, openWorkspaceFile, splitAttachments, type Preview } from '../../screens/ChatTools';
import { AttachmentThumb } from '../../shell/Composer';
import { copyText } from '../Copy';
import { Icon } from '../Icon';
import { ReplyMarkdown } from '../ReplyMarkdown';
import { saveToDevice } from '../save';
import { REACTIONS } from './reactions';

const HERE = { id: JAKE_CHAT } as Chat;
const NO_WORDS = 'Take a look at the attached files.';
const SWIPE = 56;

/** A message's own words and files. */
export function partsOf(text: string): { body: string; files: string[] } {
  const { body, files } = splitAttachments(text);
  return { body: files.length && body === NO_WORDS ? '' : body, files };
}

export const quoteOf = (it: JakeMessage): JakeQuote => {
  const { body, files } = partsOf(it.text);
  const text = (body || (files.length === 1 ? 'File' : 'Files')).replace(/\s+/g, ' ').trim();
  return { id: it.id, mine: it.mine, text: text.length > 160 ? `${text.slice(0, 160)}\u2026` : text };
};

/** A quote in one line, without the marks of its formatting. */
export const plain = (text: string) => (partsOf(text).body || 'File').replace(/\*\*|__|`|^#+ /g, '');

export function Quoted({ quote, onOpen }: { quote: JakeQuote; onOpen?: () => void }) {
  const inside = <><strong>{quote.mine ? 'You' : 'Jake'}</strong><span>{plain(quote.text)}</span></>;
  return onOpen ? <button type="button" className="jake-quote" onClick={onOpen}>{inside}</button> : <div className="jake-quote">{inside}</div>;
}

export function Bubble({ source, row, isNew, onReply, onReact, onStar, onJump, onView, onNotice, children }: {
  source: Source; row: JakeRow; isNew: boolean; onReply: (it: JakeMessage) => void; onReact: (id: string, emoji: string | null) => void;
  onStar: (id: string, on: boolean) => void; onJump: (id: string) => void; onView: (p: Preview) => void; onNotice: (text: string) => void; children?: ReactNode;
}) {
  const { message: it, day, first, last } = row;
  const { body, files } = useMemo(() => partsOf(it.text), [it.text]);
  const [menu, setMenu] = useState<{ x: number; y: number } | null>(null);
  const [pull, setPull] = useState(0);
  const touch = useRef<{ x: number; y: number; timer: number; swiping: boolean } | null>(null);
  const bubble = useRef<HTMLDivElement>(null);
  const media = files.length > 0 && files.every((f) => IMAGE.test(f));
  const sending = it.mine && it.files !== undefined && !it.error;
  const mine = it.reactions.find((r) => r.mine)?.emoji ?? null;

  const openMenu = () => { const box = bubble.current?.getBoundingClientRect(); if (box) setMenu({ x: it.mine ? box.right : box.left, y: box.top }); };
  // On a touch screen: pull right to answer, hold for everything else.
  const down = (e: PointerEvent) => {
    if (e.pointerType === 'mouse' || sending) return;
    touch.current = { x: e.clientX, y: e.clientY, swiping: false, timer: window.setTimeout(() => { touch.current = null; navigator.vibrate?.(8); openMenu(); }, 450) };
  };
  const move = (e: PointerEvent) => {
    const at = touch.current;
    if (!at) return;
    const [dx, dy] = [e.clientX - at.x, e.clientY - at.y];
    if (Math.hypot(dx, dy) > 8) window.clearTimeout(at.timer);
    if (!at.swiping && dx > 10 && dx > Math.abs(dy) * 1.5) { at.swiping = true; e.currentTarget.setPointerCapture(e.pointerId); }
    if (at.swiping) setPull(Math.max(0, Math.min(dx * 0.8, SWIPE + 14)));
  };
  const up = () => {
    if (!touch.current) return;
    window.clearTimeout(touch.current.timer);
    touch.current = null;
    if (pull >= SWIPE) onReply(it);
    setPull(0);
  };
  const stop = () => { if (touch.current) window.clearTimeout(touch.current.timer); touch.current = null; setPull(0); };
  useEffect(() => stop, []);

  return (
    <div className="jake-row" id={`jake-${it.id}`} data-mine={it.mine || undefined} data-first={first || undefined} data-last={last || undefined} data-new={isNew || undefined}>
      {day && <div className="jake-day"><span>{day}</span></div>}
      <div className="jake-line">
        <span className="jake-pull" style={{ opacity: pull / SWIPE }} aria-hidden="true"><Icon name="reply" size={16} /></span>
        <div ref={bubble} className="jake-bubble" data-media={media || undefined} data-many={files.length > 1 || undefined} data-bare={!body || undefined} data-pulled={pull > 0 || undefined} style={pull ? { transform: `translateX(${pull}px)` } : undefined} title={new Date(it.at).toLocaleString()}
          onPointerDown={down} onPointerMove={move} onPointerUp={up} onPointerCancel={stop} onDoubleClick={(e) => { if (!(e.target as HTMLElement).closest('a, button')) onReply(it); }}
          onContextMenu={(e) => { if (matchMedia('(pointer: coarse)').matches) e.preventDefault(); }}>
          <span className="sr-only">{it.mine ? 'You: ' : 'Jake: '}</span>
          {it.about === 'reminder' && <span className="jake-tag"><Icon name="clock" size={13} />Reminder</span>}
          {it.reply_to && <Quoted quote={it.reply_to} onOpen={() => onJump(it.reply_to!.id)} />}
          {files.length > 0 && <Attachments source={source} chat={HERE} files={files} onOpen={onView} />}
          {it.files && it.files.length > 0 && files.length === 0 && <ul className="attachments">{it.files.map((f) => <li key={f.name} className="attachment"><AttachmentThumb file={f} /><span className="ellipsis">{f.name}</span></li>)}</ul>}
          <div className="jake-text">
          {body && (it.mine ? <span className="jake-words">{body}</span> : <ReplyMarkdown text={body} />)}
          {(last || sending || it.starred) && <time dateTime={it.at}>{it.starred && <span className="jake-star"><Icon name="star" size={11} /><span className="sr-only">Important </span></span>}{sending ? 'Sending' : new Date(it.at).toLocaleTimeString(undefined, { hour: 'numeric', minute: '2-digit' })}</time>}
          </div>
        </div>
        {!sending && !it.error && (
          <div className="jake-acts">
            <button type="button" className="icon-btn" aria-label="Reply" title="Reply" onClick={() => onReply(it)}><Icon name="reply" size={15} /></button>
            <button type="button" className="icon-btn" aria-label="More for this message" title="More" aria-haspopup="menu" aria-expanded={menu !== null} onClick={openMenu}><Icon name="more" size={15} /></button>
          </div>
        )}
      </div>
      {it.reactions.length > 0 && (
        <div className="jake-reactions">
          {it.reactions.map((r) => (r.mine
            ? <button key="mine" type="button" aria-label={`You reacted ${nameOf(r.emoji)}. Take it off`} onClick={() => onReact(it.id, null)}>{r.emoji}</button>
            : <span key="his" role="img" aria-label={`Jake reacted ${nameOf(r.emoji)}`}>{r.emoji}</span>))}
        </div>
      )}
      {children}
      {menu && <Menu at={menu} right={it.mine} mine={mine} words={body} files={files} source={source} onNotice={onNotice}
        starred={it.starred} onStar={() => onStar(it.id, !it.starred)} onReact={(emoji) => onReact(it.id, emoji)} onReply={() => onReply(it)} onClose={() => setMenu(null)} />}
    </div>
  );
}

const nameOf = (emoji: string) => REACTIONS.find(([it]) => it === emoji)?.[1].toLowerCase() ?? emoji;

function Menu({ at, right, mine, words, files, source, starred, onStar, onReact, onReply, onNotice, onClose }: {
  at: { x: number; y: number }; right: boolean; mine: string | null; words: string; files: string[]; source: Source; starred: boolean; onStar: () => void;
  onReact: (emoji: string | null) => void; onReply: () => void; onNotice: (text: string) => void; onClose: () => void;
}) {
  const box = useRef<HTMLDivElement>(null);
  const close = useRef(onClose);
  close.current = onClose;
  useLayoutEffect(() => {
    const el = box.current;
    if (!el) return;
    el.showPopover?.();
    // Its size without the opening animation.
    const { offsetWidth: width, offsetHeight: height } = el;
    el.style.left = `${Math.max(8, Math.min(right ? at.x - width : at.x, window.innerWidth - width - 8))}px`;
    el.style.top = `${Math.max(8, Math.min(at.y - height - 6 > 60 ? at.y - height - 6 : at.y + 24, window.innerHeight - height - 8))}px`;
    el.querySelector('button')?.focus({ preventScroll: true });
    const toggled = (e: Event) => { if ((e as ToggleEvent).newState === 'closed') close.current(); };
    el.addEventListener('toggle', toggled);
    return () => el.removeEventListener('toggle', toggled);
  }, [at, right]);
  const act = (what: () => void) => () => { onClose(); what(); };
  const share = async () => {
    try {
      if (files.length === 0) { await navigator.share({ text: words }); return; }
      for (const path of files) {
        const file = await openWorkspaceFile(source, JAKE_CHAT, path);
        if (await saveToDevice(file.name, { dataUrl: file.dataUrl, text: file.content }) === 'failed') throw new Error(file.name);
      }
    } catch (e) { if ((e as Error).name !== 'AbortError') onNotice('That could not be shared. Try again.'); }
  };
  const phone = matchMedia('(pointer: coarse)').matches;
  const shares = files.length > 0 || typeof navigator.share === 'function';
  const keys = (e: React.KeyboardEvent) => {
    const step = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[e.key];
    if (!step) return;
    e.preventDefault();
    const all = [...e.currentTarget.querySelectorAll('button')];
    all.at((all.indexOf(document.activeElement as HTMLButtonElement) + step) % all.length)?.focus();
  };
  return (
    <div ref={box} popover="auto" className="jake-menu" role="menu" aria-label="Message" onKeyDown={keys}>
      <div className="jake-menu-emoji" role="group" aria-label="React">
        {REACTIONS.map(([emoji, name]) => <button key={emoji} type="button" role="menuitemradio" aria-checked={mine === emoji} aria-label={name} title={name} onClick={act(() => onReact(mine === emoji ? null : emoji))}>{emoji}</button>)}
      </div>
      <div className="jake-menu-acts">
        <Act icon="reply" name="Reply" onClick={act(onReply)} />
        {words && <Act icon="copy" name="Copy" onClick={act(() => { void copyText(words).then((ok) => onNotice(ok ? 'Copied.' : 'That could not be copied.')); })} />}
        <Act icon="star" name={starred ? 'Not important any more' : 'Important'} on={starred} onClick={act(onStar)} />
        {shares && <Act icon={files.length && !phone ? 'download' : 'export'} name={files.length && !phone ? 'Save' : 'Share'} onClick={act(() => void share())} />}
      </div>
    </div>
  );
}

function Act({ icon, name, on, onClick }: { icon: string; name: string; on?: boolean; onClick: () => void }) {
  return <button type="button" role="menuitem" data-on={on || undefined} aria-label={name} title={name} onClick={onClick}><Icon name={icon} size={18} /></button>;
}
