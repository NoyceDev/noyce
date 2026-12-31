// Jake in the website demo: a morning's conversation, and answers that say this is a demo.
import type { JakeMessage, JakeState, JakeTask } from './jake';

const ago = (minutes: number) => new Date(Date.now() - minutes * 60_000).toISOString();
const said = (id: string, mine: boolean, text: string, at: string, more: Partial<JakeMessage> = {}): JakeMessage => ({
  id, mine, text, at, about: null, task_id: null, chat_id: null, error: null, reply_to: null, reactions: [], starred: false, several: false, ...more,
});

export class DemoJake {
  private messages = [
    said('d1', true, 'Fix the flaky cart test. Leave the checkout alone.', ago(126)),
    said('news-1', false, 'On it. Codex is working on Flaky cart test.', ago(125), { about: 'working', task_id: 't1' }),
    said('d2', true, 'remind me at five to call the plumber', ago(60)),
    said('d3', false, 'Will do, at 17:00.', ago(60)),
    said('news-2', false, 'Flaky cart test is ready. Have a look first.\n\nIt passed 50 times in a row, and the checkout is untouched.', ago(4), { about: 'draft_ready', task_id: 't1' }),
  ];
  private work: JakeTask = {
    task: { id: 't1', source: 'local', ticket_key: 'T1', title: 'Flaky cart test', status: 'drafted', url: null, wait: null, updated_at: ago(4) },
    steps: [{ id: 't1/1', kind: 'implement', agent: 'codex', run_id: 'flaky', finished_at: ago(5), verdict: null }],
    outbox: [{ id: 'o1', kind: 'draft_pr_early', target: '{}', state: 'draft', external_ref: null, error: null, body: '# Wait for the cart before checking its total\n\nThe test read the total before the cart had loaded. It now waits for it.\n\n- 50 runs in a row passed' }],
  };
  private reminders = [{ id: 1, text: 'Call the plumber', repeat: 'none', act: false, due_at: new Date(new Date().setHours(17, 0, 0, 0) + (new Date().getHours() >= 17 ? 86_400_000 : 0)).toISOString() }];
  private lists = ['Milk', 'Stamps'].map((text, id) => ({ id, list: 'today', text, done_at: null as string | null }));
  private settings = {
    met: true, enabled: true, paused: false, on_phone: true, talks_in: [], machines: [], stay: false, nudges: true, tells_checks: true, morning_at: null, morning_without: [], keep_days: null, sources: ['quota', 'local'], auto_start: [], mappings: [],
    templates: {}, agent_order: [], claude_for: [], chat_agent: null, chat_model: null, daily_auto_start_cap: 5, task_cap_input_tokens: null, day_cap_input_tokens: null, trusted: {}, alerts: [],
  };

  private state(): JakeState {
    const waits = this.work.task.status === 'drafted';
    return {
      mood: waits ? 'waiting' : 'watching', line: waits ? 'Needs you for Flaky cart test' : 'Here when you need me', outfit: waits ? 'bouncer' : 'plain', chats: [],
      settings: { ...this.settings }, tasks: [this.work], brief: [], reminders: [...this.reminders], lists: [...this.lists], accounts: [], machines: {},
      usage_today: { input_tokens: 0, output_tokens: 0, cost_usd: null },
    };
  }

  /** What he answers, or null when he was not asked. Throws `note` for what needs a real computer. */
  command(request: Record<string, unknown>, note: string) {
    if (request.type !== 'jake') return null;
    const { op, id } = request;
    const thread = () => ({ messages: [...this.messages], typing: false, doing: null, earlier: false });
    const change = (to: Partial<JakeMessage>) => { this.messages = this.messages.map((it) => (it.id === id ? { ...it, ...to } : it)); return thread(); };
    switch (op) {
      case 'state': return this.state();
      case 'thread': return thread();
      case 'seen': case 'wake': return {};
      case 'memory': return { text: '' };
      case 'say':
        this.messages.push(said(String(id), true, String(request.text), ago(0)), said(`${id}-answer`, false, 'I\u2019d get an agent on that now, but this is a demo. Download Noyce and I\u2019ll do it for real.', ago(0)));
        return thread();
      case 'react': return change({ reactions: request.emoji ? [{ mine: true, emoji: String(request.emoji) }] : [] });
      case 'star': return change({ starred: request.on === true });
      case 'clear': this.messages = this.messages.filter((it) => it.id === 'news-2' || (request.keep_important && it.starred)); return thread();
      case 'search': {
        const text = String(request.text ?? '').toLowerCase();
        return { messages: this.messages.filter((it) => (!request.starred || it.starred) && it.text.toLowerCase().includes(text)) };
      }
      case 'approve': case 'discard': {
        const to = op === 'approve' ? 'published' : 'discarded';
        this.work = { ...this.work, task: { ...this.work.task, status: to }, outbox: this.work.outbox.map((it) => ({ ...it, state: to })) };
        return this.state();
      }
      case 'tick': this.lists = this.lists.map((it) => (it.id === id ? { ...it, done_at: request.done ? ago(0) : null } : it)); return this.state();
      default: throw new Error(note);
    }
  }
}
