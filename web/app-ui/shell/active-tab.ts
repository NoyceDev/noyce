/** The one phone tab that is current: open Settings wins, then Home (the chat list), then the view.
 * What Home opens belongs to Home. */
export function activeTab(view: string, sidebarOpen: boolean, settingsOpen: boolean): 'home' | 'jake' | 'tasks' | 'settings' {
  if (settingsOpen) return 'settings';
  if (sidebarOpen) return 'home';
  return view === 'jake' || view === 'tasks' ? view : 'home';
}
