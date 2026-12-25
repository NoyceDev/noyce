import '../../app-ui/app.css';
import { createRoot } from 'react-dom/client';
import { App } from '../../app-ui/shell/App';
import { offlineChatStore, type OfflineScope } from '../../app-ui/data/offline-history';
import { Outbox } from '../../app-ui/data/outbox';
import { CommandError } from '../../app-ui/data/source';
import type { JakeMessage, JakeState } from '../../app-ui/data/jake';
import type { Approval, Chat, Connection, Message, Reply, Source } from '../../app-ui/data/source';

const SCOPE: OfflineScope = { owner: 'user-e2e', desktopId: 'desk-e2e' };

const CHATS: Chat[] = [
  {
    id: 'chat-claude',
    title: 'Fix auth token refresh',
    agent: 'claude-code',
    project: 'noyce',
    state: 'idle',
    lastAt: '2026-12-06T10:00:00.000Z',
    subagents: [],
  },
  {
    id: 'chat-codex',
    title: 'Add offline tests',
    agent: 'codex',
    project: 'noyce',
    state: 'idle',
    lastAt: '2026-12-06T09:00:00.000Z',
    subagents: [],
  },
];

/** What the other computer has. */
const OTHER_CHATS: Chat[] = [{ ...CHATS[1], id: 'chat-other', title: 'Nightly build' }];

const MESSAGES: Record<string, Message[]> = {
  'chat-claude': [
    {
      id: 'm1',
      role: 'user',
      text: 'Check this screenshot and missing log.\n\nAttached files:\n- ~/.noyce/attachments/chat-claude/cached.png\n- ~/.noyce/attachments/chat-claude/uncached.log',
      tool: null,
      at: '2026-12-06T09:59:00.000Z',
    },
    {
      id: 'm2',
      role: 'assistant',
      text: 'I checked the token refresh flow and fixed the race.',
      tool: null,
      at: '2026-12-06T10:00:00.000Z',
    },
  ],
  'chat-codex': [
    {
      id: 'm3',
      role: 'user',
      text: 'Run the test suite.',
      tool: null,
      at: '2026-12-06T09:00:00.000Z',
    },
  ],
};

const TINY_PNG = 'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==';

const FROM_JAKE: JakeMessage = { id: 'j1', mine: false, text: 'The export is ready.', at: '2026-12-06T10:00:00.000Z', about: null, task_id: null, error: null, reply_to: null, reactions: [], starred: false };
const JAKE = {
  mood: 'watching', line: 'Here for you', chats: ['his'], settings: { met: true, enabled: true, paused: false },
  tasks: [], brief: [], reminders: [], lists: [], usage_today: { input_tokens: 0, output_tokens: 0, cost_usd: null },
} as JakeState;

class MockAccountSource implements Source {
  readonly kind = 'account' as const;
  readonly desktop = null;
  readonly account = {
    email: async () => 'dev@example.com',
    signOut: async () => undefined,
  };
  private listeners = new Set<() => void>();
  private state: Connection['state'] = 'ready';
  private savedAt: Record<string, string> = {};
  private hasMore: Record<string, boolean> = {};

  private host = { id: SCOPE.desktopId, name: 'Dev Desktop' };
  private offer: Connection['switchOffer'] = null;

  readonly connection: Connection = {
    get state() { return source.state; },
    get desktopName() { return source.host.name; },
    get desktopId() { return source.host.id; },
    get switchOffer() { return source.offer; },
    // Asked for in the address: with a second computer the console shows its switchers.
    hosts: new URLSearchParams(window.location.search).has('computers')
      ? [SCOPE.desktopId, 'vm'].map((id) => ({ id, name: id === 'vm' ? 'flex-pilot-vcn' : 'Dev Desktop', lastSeenAt: '', online: true, remoteEnabled: true }))
      : undefined,
    keepWaiting: () => this.setOffer(null),
    selectHost: (id: string) => {
      this.host = id === SCOPE.desktopId ? { id, name: 'Dev Desktop' } : { id, name: 'flex-pilot-vcn' };
      this.state = 'ready';
      this.setOffer(null);
    },
    onChange: (fn: () => void) => {
      this.listeners.add(fn);
      return () => this.listeners.delete(fn);
    },
  };

  setLinkState(next: Connection['state']) {
    this.state = next;
    this.listeners.forEach((fn) => fn());
    void this.outbox.reload();
    if (next === 'ready') void this.outbox.flush();
  }

  setOffer(next: Connection['switchOffer']) {
    this.offer = next;
    this.listeners.forEach((fn) => fn());
  }

  /** What reached the computer, and the answer it gives instead when set. */
  got: string[] = [];
  refuse: Record<string, unknown> | null = null;
  clock = 0;
  toJake = [FROM_JAKE];
  /** Whether a card of Jake's is open. */
  asks = false;
  readonly outbox = new Outbox({
    scope: () => ({ owner: SCOPE.owner, desktopId: this.host.id }),
    ready: () => this.state === 'ready',
    receipts: () => true,
    keeps: () => true,
    deliver: async ({ chatId, text }) => {
      if (this.state !== 'ready') throw new Error('Your desktop is offline.');
      if (this.refuse) throw new CommandError({ type: 'error', ...this.refuse });
      this.got.push(text);
      if (chatId === 'jake') this.toJake.push({ ...FROM_JAKE, id: `late-1-${this.got.length}`, mine: true, text, at: new Date().toISOString() });
      return { type: 'prompt_ack', status: 'sent' };
    },
  }, { now: () => Date.now() + this.clock });
  sendWithReceipt(chatId: string, text: string, id = 'ui-e2e') {
    return this.outbox.send(chatId, text, id, { title: CHATS.find((it) => it.id === chatId)?.title });
  }

  dataAsOf(chatId?: string): string | undefined {
    return (chatId && this.savedAt[chatId]) || '2026-12-06T10:00:00.000Z';
  }

  hasMoreOfflineMessages(chatId: string): boolean {
    return Boolean(this.hasMore[chatId]);
  }

  async chats(): Promise<Chat[]> {
    if (this.host.id !== SCOPE.desktopId) return OTHER_CHATS;
    if (this.state === 'ready') return CHATS;
    const offline = await offlineChatStore.listChats(SCOPE);
    this.savedAt = offline.savedAtByChat;
    return offline.chats;
  }

  async limits() { return []; }
  async today() { return { tokens: 0, costUsd: 0, basis: 'exact' as const }; }
  async userName() { return 'Dev'; }

  async messages(chatId: string, before?: string): Promise<Message[]> {
    if (this.state !== 'ready') {
      if (before) return [];
      const saved = await offlineChatStore.getChat(SCOPE, chatId);
      if (!saved) throw new Error('This chat is not saved on this device.');
      this.savedAt[chatId] = saved.savedAt;
      this.hasMore[chatId] = saved.hasMoreOnDesktop;
      return saved.messages;
    }
    const msgs = MESSAGES[chatId] || [];
    const chat = CHATS.find((c) => c.id === chatId) || CHATS[0];
    await offlineChatStore.saveChat(SCOPE, chat, msgs, chatId === 'chat-claude');
    this.savedAt[chatId] = new Date().toISOString();
    this.hasMore[chatId] = chatId === 'chat-claude';
    return msgs;
  }

  async send() { throw new Error('offline'); }
  async interrupt() { return; }
  async switchModel() { return; }
  async models() { return []; }
  async changes() { return []; }
  async queue() { return []; }
  async approvals(): Promise<Approval[]> {
    return this.asks ? [{ id: 'card', chatId: 'his', summary: 'May I push the branch?', detail: '2 commits' } as Approval] : [];
  }
  async decide() {
    if (this.state !== 'ready') throw new Error('Your desktop is offline.');
    this.asks = false;
  }
  async launch() { return ''; }
  async chooseFolder() { return null; }
  async projects() { return []; }
  async archiveProject() { return; }
  async deleteChat() { return; }
  async suggestion() { return null; }
  async insights() {
    return { tokens: 0, costUsd: 0, basis: 'exact' as const, cacheSavedUsd: 0, days: [], activeDays: 0, streak: 0, agents: [], projects: [] };
  }

  async command(request: Record<string, unknown>): Promise<Reply> {
    if (request.type === 'jake') {
      if (this.state !== 'ready') throw new Error('Your desktop is offline.');
      if (request.op === 'say') this.toJake.push({ ...FROM_JAKE, id: String(request.id), mine: true, text: String(request.text) });
      return request.op === 'state' ? { type: 'jake', ...JAKE } : { type: 'jake', messages: this.toJake, typing: false, doing: null, earlier: false };
    }
    if (request.type === 'repo_file') {
      const path = String(request.path || '');
      const chatId = String(request.session_id || '');
      if (this.state !== 'ready') {
        const cached = await offlineChatStore.getAttachment(SCOPE, chatId, path);
        if (cached) return { type: 'repo_file', session_id: chatId, ...cached };
        throw new Error('Connect to your desktop to view this attachment.');
      }
      if (path.endsWith('cached.png')) {
        const payload = {
          path,
          name: 'cached.png',
          kind: 'image',
          language: '',
          data_url: TINY_PNG,
          attachment: true,
        };
        await offlineChatStore.saveAttachment(SCOPE, chatId, path, payload);
        return { type: 'repo_file', session_id: chatId, ...payload };
      }
      throw new Error('Not opened yet');
    }
    // This desktop has no sign-in sync, which Settings asks for under Account.
    if (request.type === 'credential_sync') throw new Error('Unknown command');
    return { type: String(request.type || 'ok') };
  }
}

const source = new MockAccountSource();
(window as unknown as { __source: MockAccountSource }).__source = source;
(window as unknown as { __setOfflineLinkState: (s: Connection['state']) => void }).__setOfflineLinkState = (s) => source.setLinkState(s);
(window as unknown as { __offerSwitch: (o: Connection['switchOffer']) => void }).__offerSwitch = (o) => source.setOffer(o);
(window as unknown as { __selectHost: (id: string) => void }).__selectHost = (id) => source.connection.selectHost!(id);

createRoot(document.getElementById('root')!).render(<App source={source} embedded />);
