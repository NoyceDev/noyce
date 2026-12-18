// Overview: which MCP servers this chat's agent got from Noyce when it started, and which in
// scope it did not get (with the reason). Read from the record the launch wrote; names only.
import { MetaState } from '../ui/MetaState';
import { useCallback, useEffect, useState } from 'react';
import type { Chat, Source } from '../data/source';
import { Icon } from '../ui/Icon';
import { reason } from '../ui/format';
import { kindLabel, recordSummary, type ChatMcpRecord } from '../ui/mcp-servers';
import { conversationKey } from '../data/snapshot-chats';

export function McpSection({ source, chat }: { source: Source; chat: Chat }) {
  const [open, setOpen] = useState(false);
  const [record, setRecord] = useState<ChatMcpRecord | null | undefined>(undefined);
  const [error, setError] = useState('');

  const load = useCallback(() => {
    setError('');
    source.command({ type: 'chat_mcp_servers', session_id: chat.id }, 'chat_mcp_servers')
      .then((r) => setRecord((r.record as ChatMcpRecord | null) ?? null))
      .catch((e: unknown) => { setError(`Could not read this chat's MCP servers: ${reason(e, 'the desktop did not answer')}.`); setRecord((v) => v ?? null); });
  }, [source, chat.id]);
  // Read again when the chat starts or restarts, since each launch writes a new record; what
  // it showed stays until the answer, so the row does not blank on every turn.
  const conversation = conversationKey(chat);
  useEffect(() => { setRecord(undefined); }, [conversation]);
  useEffect(() => { load(); }, [load, chat.state]);

  const count = record?.attached.length ?? 0;
  const meta = record === undefined ? '' : record === null ? 'Not recorded' : count === 0 ? 'None' : String(count);

  return (
    <div>
      <button type="button" className="ov-row" aria-expanded={open} onClick={() => setOpen((v) => !v)}>
        <Icon name="tools" /><span className="grow">MCP servers</span>
        <MetaState text={meta} empty={meta === 'None'} />
        <Icon name={open ? 'chevronDown' : 'chevronRight'} size={14} />
      </button>
      {open && (
        <div className="ov-sec-body">
          {error && <p className="error" role="alert" style={{ margin: 0 }}>{error}</p>}
          {record === null && !error && (
            <p className="ov-field-hint">Noyce has no record for this chat. Chats started before this version of Noyce, or outside Noyce, show nothing here. Restart the chat to record it.</p>
          )}
          {record && (
            <>
              <p className="ov-field-hint">{recordSummary(record)} Change the list in Settings, MCP servers; a chat gets changes when it starts again.</p>
              {record.attached.map((a) => (
                <div key={a.attached_as} className="dev-card">
                  <strong className="ellipsis">{a.attached_as}</strong>
                  <span className="meta">{kindLabel(a.transport)}{a.attached_as !== a.name ? `, ${a.name} in Noyce` : ''}</span>
                  {a.note && <p className="ov-field-hint" style={{ margin: 0 }}>{a.note}</p>}
                </div>
              ))}
              {record.skipped.length > 0 && <p className="ov-field-hint" style={{ margin: 0 }}>Not added to this chat:</p>}
              {record.skipped.map((s) => (
                <div key={s.name} className="dev-card">
                  <strong className="ellipsis">{s.name}</strong>
                  <p className="ov-field-hint" style={{ margin: 0 }}>{s.reason}</p>
                </div>
              ))}
            </>
          )}
        </div>
      )}
    </div>
  );
}
