// Cost per commit (SPEC 3.8): agent usage charged to each recent commit of one project.
import { useEffect, useState } from 'react';
import { fetchLocalJson } from './local-api';

type CommitCost = { sha: string; committed_at: string; subject: string; turns: number; tokens: number; cost_usd: number; basis: string };
type Project = { id: string; name: string };

const compact = (n: number) => (n >= 1e9 ? `${(n / 1e9).toFixed(1)}B` : n >= 1e6 ? `${(n / 1e6).toFixed(1)}M` : n >= 1e3 ? `${(n / 1e3).toFixed(1)}K` : String(n));

/** Recent commits of the chosen project with tokens and cost since the previous commit. */
export function CommitCosts({ projects }: { projects: Project[] }) {
  const [projectId, setProjectId] = useState('');
  const [rows, setRows] = useState<CommitCost[] | null>(null);
  const [note, setNote] = useState('');
  const chosen = projectId || projects[0]?.id || '';

  useEffect(() => {
    if (!chosen) return;
    let live = true;
    setRows(null);
    setNote('');
    fetchLocalJson<{ commits: CommitCost[]; reason?: string }>(`/api/v1/projects/${encodeURIComponent(chosen)}/commits`)
      .then((value) => { if (live) { setRows(value.commits); setNote(value.reason || ''); } })
      .catch(() => { if (live) { setRows([]); setNote('Commit costs could not be loaded. Select Refresh.'); } });
    return () => { live = false; };
  }, [chosen]);

  if (!projects.length) return <p className="local-view-message">No projects yet.</p>;
  return (
    <div className="sp-commit-costs">
      <label htmlFor="commit-cost-project">Project</label>
      <select id="commit-cost-project" value={chosen} onChange={(event) => setProjectId(event.target.value)}>
        {projects.map((p) => <option key={p.id} value={p.id}>{p.name}</option>)}
      </select>
      {rows === null ? <p>Loading commits...</p> : rows.length === 0 ? <p className="local-view-message">{note || 'No commits found.'}</p> : (
        <table>
          <thead><tr><th scope="col">Commit</th><th scope="col">When</th><th scope="col">Tokens</th><th scope="col">Cost</th></tr></thead>
          <tbody>
            {rows.map((c) => (
              <tr key={c.sha}>
                <td><code>{c.sha.slice(0, 7)}</code> {c.subject}</td>
                <td>{new Date(c.committed_at).toLocaleString()}</td>
                <td>{c.turns ? compact(c.tokens) : '0'}</td>
                <td>{c.turns ? <>${c.cost_usd.toFixed(2)} <span className="sp-trust" title={c.basis === 'unknown' ? 'Some turns had no known price' : 'Estimated from token prices'}>{c.basis === 'unknown' ? 'PARTIAL' : 'EST'}</span></> : '-'}</td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
      <p className="local-view-message">Each commit is charged with this project's agent usage since the previous commit.</p>
    </div>
  );
}
