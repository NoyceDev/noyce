// Cost per branch and pull request (SPEC 3.8). Pull requests come from the user's own `gh` login,
// only when they ask; titles are shown here and never stored.
import { useEffect, useState } from 'react';
import { agentLabel } from '../lib/console-presentation.js';
import { fetchLocalJson } from './local-api';

type PullRequest = { number: number; title: string; state: string; url: string };
type Branch = { branch: string | null; pull_request: PullRequest | null; sessions: number; agents: string[]; tokens: number; cost_usd: number; basis: string; last_at: string };
type Report = { days: number; pull_requests: 'ok' | 'unavailable' | 'not_requested'; summary: { merged: number; cost_usd: number; per_pr_usd: number | null; basis: string }; branches: Branch[] };
type Project = { id: string; name: string };

const compact = (n: number) => (n >= 1e9 ? `${(n / 1e9).toFixed(1)}B` : n >= 1e6 ? `${(n / 1e6).toFixed(1)}M` : n >= 1e3 ? `${(n / 1e3).toFixed(1)}K` : String(n));
const trust = (basis: string) => <span className="sp-trust" title={basis === 'unknown' ? 'Some turns had no known price' : 'Estimated from token prices'}>{basis === 'unknown' ? 'PARTIAL' : 'EST'}</span>;

/** Branches (and their pull requests) of the chosen project with AI cost over the last 90 days. */
export function BranchCosts({ projects }: { projects: Project[] }) {
  const [projectId, setProjectId] = useState('');
  const [withPrs, setWithPrs] = useState(false);
  const [report, setReport] = useState<Report | null>(null);
  const [failed, setFailed] = useState(false);
  const chosen = projectId || projects[0]?.id || '';

  useEffect(() => {
    if (!chosen) return;
    let live = true;
    setReport(null);
    setFailed(false);
    fetchLocalJson<Report>(`/api/v1/projects/${encodeURIComponent(chosen)}/branches?days=90${withPrs ? '&prs=1' : ''}`)
      .then((value) => { if (live) setReport(value); })
      .catch(() => { if (live) setFailed(true); });
    return () => { live = false; };
  }, [chosen, withPrs]);

  if (!projects.length) return <p className="local-view-message">No projects yet.</p>;
  const s = report?.summary;
  return (
    <div className="sp-commit-costs">
      <div className="sp-branch-controls">
        <label htmlFor="branch-cost-project">Project</label>
        <select id="branch-cost-project" value={chosen} onChange={(event) => setProjectId(event.target.value)}>
          {projects.map((p) => <option key={p.id} value={p.id}>{p.name}</option>)}
        </select>
        <button type="button" className="btn-control" disabled={withPrs && !report} onClick={() => setWithPrs(true)}>
          {withPrs ? (report ? 'Refresh pull requests' : 'Looking up...') : 'Look up pull requests'}
        </button>
      </div>
      {report?.pull_requests === 'unavailable' && <p className="local-view-message">Pull requests are unavailable. Install the GitHub CLI and run gh auth login, then try again. Costs per branch are below.</p>}
      {s && s.merged > 0 && <p className="sp-branch-summary">{s.merged} PRs merged in {report?.days} days, ${s.cost_usd.toFixed(2)} {trust(s.basis)}, about ${(s.per_pr_usd ?? 0).toFixed(2)} per PR</p>}
      {failed ? <p className="local-view-message">Branch costs could not be loaded. Select Refresh.</p> : !report ? <p>Loading branches...</p> : report.branches.length === 0 ? <p className="local-view-message">No agent usage in this project in the last {report.days} days.</p> : (
        <table>
          <thead><tr><th scope="col">Branch or pull request</th><th scope="col">Agents</th><th scope="col">Tokens</th><th scope="col">Cost</th></tr></thead>
          <tbody>
            {report.branches.map((b) => (
              <tr key={b.branch ?? '(unassigned)'}>
                <td title={b.branch ?? 'Turns on the default branch or before any branch was recorded'}>
                  {b.pull_request ? <><code>#{b.pull_request.number}</code> {b.pull_request.title} <span className="sp-trust">{b.pull_request.state}</span></> : b.branch ? <code>{b.branch}</code> : <em>Unassigned</em>}
                </td>
                <td>{b.agents.map((a) => agentLabel(a)).join(', ')} · {b.sessions}</td>
                <td>{compact(b.tokens)}</td>
                <td>${b.cost_usd.toFixed(2)} {trust(b.basis)}</td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
      <p className="local-view-message">Each agent turn counts toward the branch checked out at the time; work on the default branch stays unassigned. Pull requests are looked up with your GitHub CLI only when you ask.</p>
    </div>
  );
}
