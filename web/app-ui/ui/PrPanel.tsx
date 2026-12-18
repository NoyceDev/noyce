// The Overview's "Pull request" row: a glance at this chat's pull request ("#42 open · 2 checks
// failing", "#42 draft", "#42 merged", "None yet") that opens the pull request tab. Everything you
// work in (threads, checks, actions, the create form, watching CI) lives in that tab (PrTab.tsx).
import { MetaState } from './MetaState';
import { useCallback, useEffect, useRef, useState } from 'react';
import type { Chat, Source } from '../data/source';
import { forgeLabels } from '../shell/forge';
import { Icon } from './Icon';
import { prGlance, type PrGlanceData } from './pr-review';
import { conversationKey } from '../data/snapshot-chats';

export function PrLoopSection({ source, chat, onOpenPr }: {
  source: Source;
  chat: Chat;
  /** Opens (or focuses) the pull request tab; `new` opens the create form. */
  onOpenPr: (target: number | 'new') => void;
}) {
  const [glance, setGlance] = useState<PrGlanceData | null>(null);
  const [failed, setFailed] = useState<string | null>(null);
  const inFlight = useRef(false);

  const load = useCallback(async () => {
    if (inFlight.current) return;
    inFlight.current = true;
    try {
      const reply = await source.command({ type: 'git_pr_status', session_id: chat.id }, 'git_pr_status', 30000);
      const pr = reply.pr as PrGlanceData | undefined;
      if (pr) { setGlance(pr); setFailed(null); } else setFailed('The forge returned no details. Open the tab to retry.');
    } catch (cause) {
      setFailed(cause instanceof Error ? cause.message : 'Noyce did not answer. Open the tab to retry.');
    } finally {
      inFlight.current = false;
    }
  }, [source, chat.id]);

  // Another chat starts blank; the same chat under its agent's own id keeps what it showed.
  const conversation = conversationKey(chat);
  useEffect(() => { setGlance(null); setFailed(null); }, [conversation]);
  useEffect(() => {
    void load();
    // A glance, not a watch: read again every two minutes while the window is in view.
    const id = window.setInterval(() => { if (document.visibilityState === 'visible') void load(); }, 120000);
    return () => window.clearInterval(id);
  }, [load]);

  const status = prGlance(glance, failed);
  const number = glance?.existing_pr?.number;
  const noun = forgeLabels(glance?.forge).requestLabel;
  return (
    <button type="button" className="ov-row pr-ov-row"
      aria-label={`${noun}: ${status.text}. Opens in a tab.`}
      title={status.title ?? (number ? `Open ${status.text.split(' ')[0]} in a tab` : `Open a ${noun.toLowerCase()} for this branch`)}
      onClick={() => { onOpenPr(number ?? 'new'); void load(); }}>
      <Icon name="branch" />
      <span className="grow">{noun}</span>
      <MetaState text={status.text} empty={status.text === 'None yet'} className={`pr-ov-status${status.tone ? ` ${status.tone}` : ''}`} />
      <Icon name="forward" size={14} />
    </button>
  );
}
