// Settings > (an integration) > Agent tools: what agents in this profile's chats may write to the
// service with Noyce's typed tools (noyce_github and so on). Ask first is the default: each write
// shows the account, the target and the exact text for approval, on the desktop or a phone.
// Works the same on the desktop and on a phone over Remote.
import { useEffect, useState } from 'react';
import type { Source } from '../data/source';
import { useDataChanged } from '../data/changes';
import { Group, Row, Segmented } from './Settings';

export type AgentToolProvider = 'github' | 'gitlab' | 'bitbucket' | 'jira' | 'linear' | 'slack' | 'discord';
type Policy = 'ask' | 'allow' | 'off';
type PolicyReply = { type: 'agent_tool_policy'; profile_id: string; policies: Partial<Record<AgentToolProvider, Policy>>; allow_lapsed?: AgentToolProvider[] };

const OPTIONS: [Policy, string][] = [['ask', 'Ask first'], ['allow', 'Allow'], ['off', 'Off']];

function describe(policy: Policy, name: string, postsOnly: boolean): string {
  const act = postsOnly ? 'post' : 'comment, post or change anything';
  switch (policy) {
    case 'allow': return `Agents in this profile's chats ${postsOnly ? 'post' : 'write'} to ${name} without asking, as this profile's account.`;
    case 'off': return postsOnly ? `Agents cannot post to ${name}.` : `Agents can read ${name} but cannot write to it.`;
    default: return `Agents in this profile's chats ask before they ${act} in ${name}. You see the account, the target and the exact text, here or on your phone.`;
  }
}

// An Allow chosen before the tool could do some of the writes it can do now asks first again.
function lapsedNote(name: string): string {
  return `You chose Allow when agents could do less in ${name}. They can now do more, such as create issues or close and move them, so they ask first again. Choose Allow again to let them do all of it without asking.`;
}

function message(e: unknown, fallback: string): string {
  return e instanceof Error && e.message ? e.message : fallback;
}

export function AgentToolsRow({ source, provider, name }: { source: Source; provider: AgentToolProvider; name: string }) {
  const [policy, setPolicy] = useState<Policy | null>(null);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState('');
  const [lapsed, setLapsed] = useState(false);
  // Opened before the desktop answered: read again once the link is there.
  const [link, setLink] = useState(0);
  useDataChanged(source, [], () => setLink((n) => n + 1));
  const postsOnly = provider === 'slack' || provider === 'discord';

  useEffect(() => {
    let live = true;
    source.command({ type: 'agent_tool_policy' }, 'agent_tool_policy')
      .then((reply) => {
        if (!live) return;
        const r = reply as unknown as PolicyReply;
        setPolicy(r.policies[provider] ?? 'ask'); setLapsed(r.allow_lapsed?.includes(provider) ?? false); setError('');
      })
      .catch((e: unknown) => { if (live) setError(`Could not load the Agent tools setting: ${message(e, 'Noyce did not answer')}. Reopen Settings to try again.`); });
    return () => { live = false; };
  }, [source, provider, link]);

  const choose = async (next: Policy) => {
    if (next === policy || saving) return;
    const before = policy;
    setPolicy(next); setSaving(true); setError('');
    try {
      const reply = await source.command({ type: 'agent_tool_policy_set', provider, policy: next }, 'agent_tool_policy') as unknown as PolicyReply;
      setPolicy(reply.policies[provider] ?? next);
      setLapsed(reply.allow_lapsed?.includes(provider) ?? false);
    } catch (e) {
      setPolicy(before);
      setError(`Could not save the Agent tools setting: ${message(e, 'Noyce did not answer')}. It is still ${OPTIONS.find(([v]) => v === before)?.[1] ?? 'Ask first'}; try again.`);
    } finally {
      setSaving(false);
    }
  };

  return (
    <Group>
      <div className="agent-tools-row">
        <Row title="Agent tools" desc={policy ? describe(policy, name, postsOnly) : `What agents may ${postsOnly ? 'post' : 'write'} to ${name} with Noyce's tools.`}>
          <Segmented value={policy ?? 'ask'} options={OPTIONS} label={`Agent tools: what agents may ${postsOnly ? 'post' : 'write'} to ${name}`}
            disabled={policy === null || saving} onChange={(v) => void choose(v)} />
        </Row>
        {lapsed && policy === 'ask' && <div className="set-row"><p className="small" role="status">{lapsedNote(name)}</p></div>}
        {error && <div className="set-row"><p className="error small" role="alert">{error}</p></div>}
      </div>
    </Group>
  );
}
