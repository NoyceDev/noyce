// The app frame shared by desktop, web and phone. Navigation lives in the URL hash so
// Back/Forward and reloads keep your place.
import { useCallback, useEffect, useState } from 'react';
import type { Chat as ChatItem, ProviderLimits, Source, Today } from '../data/source';
import { money, compact } from '../ui/format';
import { Icon, Mark } from '../ui/Icon';
import { Resizer, useStoredWidth } from '../ui/Resizer';
import { Home } from '../screens/Home';
import { Chat } from '../screens/Chat';
import { Settings } from '../screens/Settings';
import { Insights } from '../screens/Insights';
import { Automations } from '../screens/Automations';
import { Sidebar } from './Sidebar';

type Route = { view: 'home' | 'chat' | 'insights' | 'automations'; chatId: string | null };

function readRoute(): Route {
  const hash = window.location.hash.replace(/^#\/?/, '');
  const [view, id] = hash.split('/');
  if (view === 'chat' && id) return { view: 'chat', chatId: decodeURIComponent(id) };
  if (view === 'insights' || view === 'automations') return { view, chatId: null };
  return { view: 'home', chatId: null };
}

function go(view: string, id?: string) {
  window.location.hash = id ? `#/${view}/${encodeURIComponent(id)}` : `#/${view}`;
}

export function App({ source }: { source: Source }) {
  const [route, setRoute] = useState<Route>(readRoute);
  const [chats, setChats] = useState<ChatItem[] | null>(null);
  const [limits, setLimits] = useState<ProviderLimits[] | null>(null);
  const [today, setToday] = useState<Today | null>(null);
  const [name, setName] = useState<string | null>(null);
  const [agent, setAgent] = useState('claude-code');
  const [sidebarWidth, setSidebarWidth] = useStoredWidth('gnomcode-app-sidebar', 300, 220, 460);
  const [sidebarOpen, setSidebarOpen] = useState(true);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [panelOpen, setPanelOpen] = useState(() => {
    try { return localStorage.getItem('gnomcode-app-panel') !== 'closed'; } catch { return true; }
  });
  useEffect(() => {
    try { localStorage.setItem('gnomcode-app-panel', panelOpen ? 'open' : 'closed'); } catch { /* storage unavailable */ }
  }, [panelOpen]);

  const refresh = useCallback(() => {
    source.chats().then(setChats).catch(() => setChats((c) => c ?? []));
    source.limits().then(setLimits).catch(() => setLimits((l) => l ?? []));
    source.today().then(setToday).catch(() => undefined);
  }, [source]);

  useEffect(() => {
    refresh();
    source.userName().then(setName).catch(() => undefined);
    const timer = window.setInterval(refresh, 15000);
    const onHash = () => setRoute(readRoute());
    window.addEventListener('hashchange', onHash);
    return () => {
      window.clearInterval(timer);
      window.removeEventListener('hashchange', onHash);
    };
  }, [refresh, source]);

  // A subagent opens like any chat; it is found inside its parent.
  const current = route.chatId ? (chats || []).flatMap((c) => [c, ...c.subagents]).find((c) => c.id === route.chatId) : null;

  return (
    <div className="app">
      <header className="titlebar">
        <Mark />
        <button type="button" className="icon-btn" style={{ marginLeft: 12 }} aria-label={sidebarOpen ? 'Hide sidebar' : 'Show sidebar'} aria-pressed={sidebarOpen} onClick={() => setSidebarOpen((v) => !v)}><Icon name="sidebar" size={18} /></button>
        <button type="button" className="icon-btn" aria-label="Back" onClick={() => window.history.back()}><Icon name="back" size={18} /></button>
        <button type="button" className="icon-btn" aria-label="Forward" onClick={() => window.history.forward()}><Icon name="forward" size={18} /></button>
        <button type="button" className="icon-btn" aria-label="Search"><Icon name="search" size={18} /></button>
        {current && <div className="crumb"><span>{current.project}</span><span aria-hidden="true">/</span><b>{current.title}</b></div>}
        <span className="spacer" />
        {today && <span className="today">Today {money(today.costUsd, today.basis)} · {compact(today.tokens)} tokens</span>}
        {route.view === 'chat' && current && (
          <button type="button" className="icon-btn" aria-label={panelOpen ? 'Hide overview' : 'Show overview'} aria-pressed={panelOpen} onClick={() => setPanelOpen((v) => !v)}><Icon name="panel" size={18} /></button>
        )}
      </header>

      <div className="body">
        {sidebarOpen && (
          <>
            <Sidebar chats={chats} width={sidebarWidth} view={route.view} chatId={route.chatId} onNavigate={(v) => go(v)} onOpenChat={(id) => go('chat', id)} onSettings={() => setSettingsOpen(true)} />
            <Resizer width={sidebarWidth} onChange={setSidebarWidth} side="left" label="Resize sidebar" />
          </>
        )}
        {route.view === 'home' && (
          <Home source={source} name={name} chats={chats} limits={limits} agent={agent} onAgent={setAgent} onOpenChat={(id) => go('chat', id)} onLaunched={(id) => { refresh(); go('chat', id); }} />
        )}
        {route.view === 'chat' && current && <Chat key={current.id} source={source} chat={current} limits={limits} onOpenChat={(id) => go('chat', id)} panelOpen={panelOpen} />}
        {route.view === 'chat' && !current && (
          <main className="panel empty" style={{ flex: 1 }}>{chats === null ? 'Loading...' : 'This chat is not on this computer.'}</main>
        )}
        {route.view === 'insights' && <Insights source={source} />}
        {route.view === 'automations' && <Automations source={source} />}
      </div>

      <nav className="tabs" aria-label="Main">
        <button type="button" className="tab" aria-current={route.view === 'home' ? 'page' : undefined} onClick={() => go('home')}><Icon name="home" size={21} />Home</button>
        <button type="button" className="tab" aria-current={route.view === 'chat' ? 'page' : undefined} onClick={() => go('home')}><Icon name="chats" size={21} />Chats</button>
        <button type="button" className="tab" aria-current={route.view === 'insights' ? 'page' : undefined} onClick={() => go('insights')}><Icon name="insights" size={21} />Insights</button>
        <button type="button" className="tab" aria-current={settingsOpen ? 'page' : undefined} onClick={() => setSettingsOpen(true)}><Icon name="settings" size={21} />Settings</button>
      </nav>
      {settingsOpen && <Settings source={source} onClose={() => setSettingsOpen(false)} />}
    </div>
  );
}
