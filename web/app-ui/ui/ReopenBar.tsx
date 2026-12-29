// One quiet line after a restart: the chats that were running, and opening them again. Nothing is
// opened by itself, because each agent takes memory and maybe some of a limit.
import { useCallback, useEffect, useId, useState } from 'react';
import type { Source } from '../data/source';
import { announceChange, useDataChanged } from '../data/changes';
import { Icon } from './Icon';
import { agentName, reason } from './format';
import { useRefreshOnReturn } from './live';
import { reopenLine, stillOpening, type ClosedChat } from './reopen';

export function ReopenBar({ source }: { source: Source }) {
  const id = useId();
  const [list, setList] = useState<ClosedChat[]>([]);
  const [opening, setOpening] = useState<string[]>([]);
  const [choosing, setChoosing] = useState(false);
  const [left, setLeft] = useState<string[]>([]);
  const [goOn, setGoOn] = useState(false);
  const [failed, setFailed] = useState('');
  const [expired, setExpired] = useState('');
  const [hovered, setHovered] = useState(false);
  const [focused, setFocused] = useState(false);
  // An older Noyce on the computer does not know the question: then there is no line.
  const load = useCallback(() => source.command({ type: 'reopen_list' }, 'reopen_list', 10000)
    .then((r) => {
      const chats = Array.isArray(r.chats) ? (r.chats as ClosedChat[]) : [];
      setList(chats);
      if (!chats.length) setExpired('');
      // Done: a chat that is here again after another restart is offered again, not being opened.
      setOpening((asked) => (stillOpening(chats, asked) ? asked : []));
    }).catch(() => undefined), [source]);
  const busy = stillOpening(list, opening);
  const offer = JSON.stringify(list.map((chat) => chat.session_id).sort());
  const hasOffer = list.length > 0;
  const needsAttention = Boolean(failed) || list.some((chat) => chat.reason);
  useEffect(() => {
    if (!hasOffer || offer === expired || busy || choosing || needsAttention || hovered || focused) return;
    const timer = window.setTimeout(() => setExpired(offer), 10_000);
    return () => window.clearTimeout(timer);
  }, [hasOffer, offer, expired, busy, choosing, needsAttention, hovered, focused]);
  useEffect(() => {
    void load();
    const timer = window.setInterval(() => { if (!document.hidden) void load(); }, busy ? 2000 : 20000);
    return () => window.clearInterval(timer);
  }, [load, busy]);
  useRefreshOnReturn(() => void load());
  useDataChanged(source, ['chats'], () => void load());
  if (!hasOffer || (offer === expired && !needsAttention)) return null;

  const chosen = list.map((c) => c.session_id).filter((it) => !choosing || !left.includes(it));
  const reopen = () => {
    setFailed(''); setChoosing(false); setOpening(chosen);
    setList((now) => now.map((c) => (chosen.includes(c.session_id) ? { ...c, reason: null } : c)));
    void source.command({ type: 'reopen_chats', sessions: chosen, workers_go_on: goOn }, 'reopen_chats', 60000)
      .then(() => { announceChange(source, ['chats', 'workers', 'orchestration']); return load(); })
      .catch((e: Error) => { setOpening([]); setFailed(`The chats were not reopened: ${reason(e, 'the computer did not answer')}. Try again.`); });
  };
  const dismiss = () => {
    void source.command({ type: 'reopen_dismiss', sessions: list.map((c) => c.session_id) }, 'reopen_dismiss', 15000)
      .then(() => setList([])).catch((e: Error) => setFailed(`The line was not dismissed: ${reason(e, 'the computer did not answer')}. Try again.`));
  };
  const stuck = list.filter((c) => c.reason);
  const agent = (c: ClosedChat) => agentName(c.agent.replace(/^generic-cli:/, ''));
  const name = (c: ClosedChat) => c.title || `${agent(c)} chat`;
  return (
    <section className="reopen-bar" aria-label="Chats that were running"
      onPointerEnter={(event) => { if (event.pointerType === 'mouse') setHovered(true); }}
      onPointerLeave={() => setHovered(false)}
      onFocus={() => setFocused(true)}
      onBlur={(event) => { if (!event.currentTarget.contains(event.relatedTarget)) setFocused(false); }}>
      <div className="reopen-line">
        <span className="grow" role="status">{reopenLine(list, opening)}</span>
        {!busy && <>
          {list.some((c) => c.worker && chosen.includes(c.session_id)) && (
            <label className="reopen-check"><input className="control-check" type="checkbox" checked={goOn} onChange={(e) => setGoOn(e.target.checked)} />Let workers go on</label>
          )}
          <button type="button" className="btn sm outline" disabled={!chosen.length} onClick={reopen}>{choosing ? `Reopen ${chosen.length}` : 'Reopen all'}</button>
          <button type="button" className="btn sm outline" aria-expanded={choosing} aria-controls={id} onClick={() => { setChoosing((v) => !v); setLeft([]); }}>Choose</button>
          <button type="button" className="icon-btn reopen-close" aria-label="Dismiss" title="Dismiss. The chats stay in the sidebar, and each can be resumed there." onClick={dismiss}><Icon name="close" size={16} /></button>
        </>}
      </div>
      {choosing && (
        <ul id={id} className="reopen-list">
          {list.map((c) => (
            <li key={c.session_id}>
              <label className="reopen-check">
                <input className="control-check" type="checkbox" checked={!left.includes(c.session_id)}
                  onChange={(e) => setLeft((now) => (e.target.checked ? now.filter((it) => it !== c.session_id) : [...now, c.session_id]))} />
                <span className="grow ellipsis">{name(c)}</span>
                <span className="meta">{agent(c)}{c.worker ? ', worker' : ''}</span>
              </label>
            </li>
          ))}
        </ul>
      )}
      {!choosing && stuck.length > 0 && (
        <ul className="reopen-list">
          {stuck.map((c) => <li key={c.session_id} className="reopen-stuck"><b>{name(c)}</b> <span>{c.reason}</span></li>)}
        </ul>
      )}
      {failed && <p className="error small" role="alert">{failed}</p>}
    </section>
  );
}
