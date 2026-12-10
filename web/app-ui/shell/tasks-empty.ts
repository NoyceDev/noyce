// Why the Tasks list is empty, so the empty state can name the cause and the next step.
export function tasksEmptyReason(provider: 'github' | 'linear', query: string, state: 'open' | 'closed' | 'all'): { title: string; reason: string } {
  const where = provider === 'github' ? 'GitHub issues' : 'Linear tickets';
  if (query.trim()) return { title: 'Nothing matches your search', reason: `No ${where} match "${query.trim()}". Clear the search to see everything.` };
  if (state === 'open') return { title: `No open ${where}`, reason: 'Switch Show to All or Closed to see finished work.' };
  if (state === 'closed') return { title: `No closed ${where}`, reason: 'Nothing has been closed yet. Switch Show to Open or All.' };
  return { title: `No ${where} found`, reason: provider === 'github' ? 'This repository has no issues yet.' : 'This Linear workspace has no tickets for you yet.' };
}
