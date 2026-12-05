// The banner in a worker's own chat: which lead chat started it, with a way back. The workers
// themselves are listed in the Workers pane (WorkersPane.tsx).
import { useEffect, useState } from 'react';
import type { Chat, Source } from '../data/source';

/** Shown in a worker's own chat: which lead started it, with a way back. */
export function WorkerOfBanner({ source, chat, onOpenChat }: { source: Source; chat: Chat; onOpenChat: (id: string) => void }) {
  const [lead, setLead] = useState<{ id: string; title: string } | null>(null);
  useEffect(() => {
    let live = true;
    setLead(null);
    void source.command({ type: 'workers_of', session_id: chat.hostedId || chat.id }, 'workers_of', 10000)
      .then(async (r) => {
        const of = r.worker_of as { lead_id: string } | null;
        if (!of || !live) return;
        const title = await source.chats().then((all) => all.find((c) => c.id === of.lead_id)?.title).catch(() => undefined);
        if (live) setLead({ id: of.lead_id, title: title || 'the lead chat' });
      })
      .catch(() => undefined);
    return () => { live = false; };
  }, [source, chat.id, chat.hostedId]);
  if (!lead) return null;
  return (
    <section className="chat-lineage" aria-label="Lead chat">
      <div className="grow"><div className="ov-label">Worker of</div><strong>{lead.title}</strong></div>
      <button type="button" className="btn sm" onClick={() => onOpenChat(lead.id)}>Open lead chat</button>
    </section>
  );
}
