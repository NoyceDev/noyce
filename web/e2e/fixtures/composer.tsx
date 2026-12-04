import { useState } from 'react';
import { createRoot } from 'react-dom/client';
import { Composer } from '../../app-ui/shell/Composer';
import type { Connection, Source, Model, ProviderLimits } from '../../app-ui/data/source';

const listeners = new Set<() => void>();
const connection: Connection & { state: Connection['state']; desktopId: string } = {
  state: 'connecting', desktopName: 'Fixture desktop', desktopId: 'one',
  onChange: (callback) => { listeners.add(callback); return () => { listeners.delete(callback); }; },
};
const providers = [['claude-code', 'Claude Code'], ['codex', 'Codex'], ['antigravity', 'Antigravity']];
const models = providers.flatMap(([agent, name]) => [1, 2].map((index) => ({
  agent, id: `${agent}-${index}`, name: `${name} model ${index}`,
  reasoningEffort: { levels: ['low', 'high'], default: 'high' },
}))) as Model[];
const limits = providers.map(([provider, name]) => ({ provider, name, windows: [], headline: null, note: null, plan: null })) as ProviderLimits[];
let modelFailure = false;
const source = {
  kind: 'account', connection,
  models: async () => {
    if (connection.state !== 'ready') throw new Error('Your desktop is not connected.');
    if (modelFailure) throw new Error('Catalog unavailable.');
    return models;
  },
  command: async (request: { type: string }) => ({ type: request.type, specs: [], profiles: [] }),
} as unknown as Source;

Object.assign(window, { fixtureConnection: (state: Connection['state'], desktopId = 'one', failModels = false) => {
  connection.state = state;
  connection.desktopId = desktopId;
  modelFailure = failModels;
  listeners.forEach((callback) => callback());
} });

function Fixture() {
  const [agent, setAgent] = useState('codex');
  const [model, setModel] = useState<string | null>('codex-1');
  return <Composer source={source} limits={limits} agent={agent} model={model} project={null}
    onAgent={(agent, model) => { setAgent(agent); setModel(model); }} effortOnLaunch
    placeholder="Write a message" onSend={async () => true} onPreviewFile={() => {}} />;
}
createRoot(document.getElementById('fixture')!).render(<Fixture />);
