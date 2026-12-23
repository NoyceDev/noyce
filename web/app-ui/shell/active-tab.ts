/** The one phone tab that is current: open Settings wins, then the open chat list, then the view. */
export function activeTab(view: string, sidebarOpen: boolean, settingsOpen: boolean): 'chats' | 'jake' | 'tasks' | 'hosts' | 'settings' | null {
  if (settingsOpen) return 'settings';
  if (sidebarOpen) return 'chats';
  if (view === 'insights') return 'settings';
  if (view === 'home' || view === 'chat') return 'chats';
  return view === 'jake' || view === 'tasks' || view === 'hosts' ? view : null;
}
