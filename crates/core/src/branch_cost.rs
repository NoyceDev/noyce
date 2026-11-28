//! Cost per branch and pull request (SPEC 3.8). Each session's usage is charged to the one git
//! branch it ran on; sessions on a default branch, with no branch, or that switched branches are
//! "unassigned" rather than guessed. Pure: callers supply sessions from the store and, optionally,
//! pull requests from `gh`.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::TrustLevel;

/// Branch names treated as shared trunks, never as a unit of work.
pub const DEFAULT_BRANCHES: [&str; 4] = ["main", "master", "trunk", "develop"];

/// Usage of one session within the reporting period.
#[derive(Debug, Clone)]
pub struct SessionUsage {
    /// Agent id, e.g. `claude-code`.
    pub agent: String,
    /// Distinct branches the session was seen on.
    pub branches: Vec<String>,
    /// Agent turns.
    pub turns: u64,
    /// Tokens billed.
    pub tokens: u64,
    /// Priced cost in USD.
    pub cost_usd: f64,
    /// Whether any turn had no known price.
    pub unpriced: bool,
    /// Latest turn time.
    pub last_at: DateTime<Utc>,
}

/// A pull request as listed by `gh pr list --json number,title,state,url,headRefName`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PullRequest {
    /// PR number.
    pub number: u64,
    /// Title; shown locally, never persisted.
    pub title: String,
    /// `OPEN`, `MERGED` or `CLOSED`.
    pub state: String,
    /// Web URL.
    pub url: String,
    /// Head branch name.
    #[serde(rename = "headRefName")]
    pub head_ref_name: String,
}

/// Usage charged to one branch, or to "unassigned" when `branch` is `None`.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct BranchCost {
    /// Branch name; `None` collects unassigned sessions.
    pub branch: Option<String>,
    /// Matching pull request, newest first by number, when looked up.
    pub pull_request: Option<PullRequest>,
    /// Sessions charged here.
    pub sessions: u64,
    /// Distinct agents, sorted.
    pub agents: Vec<String>,
    /// Agent turns.
    pub turns: u64,
    /// Tokens.
    pub tokens: u64,
    /// Priced cost.
    pub cost_usd: f64,
    /// `estimated`, or `unknown` when some turns were unpriced.
    pub basis: TrustLevel,
    /// Latest turn time.
    pub last_at: DateTime<Utc>,
}

/// Period summary over merged pull requests.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct MergedSummary {
    /// Merged pull requests with recorded AI usage.
    pub merged: u64,
    /// Their total cost.
    pub cost_usd: f64,
    /// Average cost per merged PR; `None` when there are none.
    pub per_pr_usd: Option<f64>,
    /// `estimated`, or `unknown` when any of them had unpriced turns.
    pub basis: TrustLevel,
}

fn work_branch(session: &SessionUsage) -> Option<&str> {
    match session.branches.as_slice() {
        [only] if !DEFAULT_BRANCHES.contains(&only.as_str()) && only != "HEAD" => Some(only),
        _ => None,
    }
}

/// Groups session usage by work branch and attaches pull requests by head branch.
/// Returns branches newest first, with unassigned last.
#[must_use]
pub fn group_by_branch(sessions: &[SessionUsage], pulls: &[PullRequest]) -> Vec<BranchCost> {
    let mut groups: Vec<BranchCost> = Vec::new();
    for session in sessions {
        let branch = work_branch(session).map(str::to_owned);
        let index = match groups.iter().position(|g| g.branch == branch) {
            Some(index) => index,
            None => {
                groups.push(BranchCost {
                    pull_request: branch.as_deref().and_then(|b| {
                        pulls
                            .iter()
                            .filter(|p| p.head_ref_name == b)
                            .max_by_key(|p| p.number)
                            .cloned()
                    }),
                    branch,
                    sessions: 0,
                    agents: Vec::new(),
                    turns: 0,
                    tokens: 0,
                    cost_usd: 0.0,
                    basis: TrustLevel::Estimated,
                    last_at: session.last_at,
                });
                groups.len() - 1
            }
        };
        let group = &mut groups[index];
        group.sessions += 1;
        if !group.agents.contains(&session.agent) {
            group.agents.push(session.agent.clone());
            group.agents.sort();
        }
        group.turns += session.turns;
        group.tokens += session.tokens;
        group.cost_usd += session.cost_usd;
        if session.unpriced {
            group.basis = TrustLevel::Unknown;
        }
        group.last_at = group.last_at.max(session.last_at);
    }
    groups.sort_by(|a, b| {
        a.branch
            .is_none()
            .cmp(&b.branch.is_none())
            .then(b.last_at.cmp(&a.last_at))
    });
    groups
}

/// Summarizes merged pull requests among the groups.
#[must_use]
pub fn merged_summary(groups: &[BranchCost]) -> MergedSummary {
    let merged: Vec<&BranchCost> = groups
        .iter()
        .filter(|g| g.pull_request.as_ref().is_some_and(|p| p.state == "MERGED"))
        .collect();
    let cost_usd: f64 = merged.iter().map(|g| g.cost_usd).sum();
    MergedSummary {
        merged: merged.len() as u64,
        cost_usd,
        per_pr_usd: (!merged.is_empty()).then(|| cost_usd / merged.len() as f64),
        basis: if merged.iter().any(|g| g.basis == TrustLevel::Unknown) {
            TrustLevel::Unknown
        } else {
            TrustLevel::Estimated
        },
    }
}

/// Parses `gh pr list --json number,title,state,url,headRefName`; anything else yields none.
#[must_use]
pub fn parse_pull_requests(json: &str) -> Vec<PullRequest> {
    serde_json::from_str::<Vec<PullRequest>>(json)
        .unwrap_or_default()
        .into_iter()
        .map(|mut p| {
            p.title = p.title.chars().take(200).collect();
            p
        })
        .filter(|p| p.url.starts_with("https://"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(hour: u32) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(&format!("2026-11-28T{hour:02}:00:00Z"))
            .map(|t| t.with_timezone(&Utc))
            .unwrap_or_default()
    }

    fn session(
        agent: &str,
        branches: &[&str],
        cost: f64,
        unpriced: bool,
        hour: u32,
    ) -> SessionUsage {
        SessionUsage {
            agent: agent.to_owned(),
            branches: branches.iter().map(|b| (*b).to_owned()).collect(),
            turns: 2,
            tokens: 100,
            cost_usd: cost,
            unpriced,
            last_at: at(hour),
        }
    }

    fn pr(number: u64, branch: &str, state: &str) -> PullRequest {
        PullRequest {
            number,
            title: format!("PR {number}"),
            state: state.to_owned(),
            url: format!("https://github.com/o/r/pull/{number}"),
            head_ref_name: branch.to_owned(),
        }
    }

    #[test]
    fn sessions_group_by_branch_and_trunk_or_switched_go_unassigned() {
        let sessions = [
            session("claude-code", &["feat/a"], 2.0, false, 9),
            session("codex", &["feat/a"], 1.0, false, 10),
            session("claude-code", &["main"], 5.0, false, 11),
            session("claude-code", &["feat/b", "feat/c"], 4.0, false, 12),
            session("codex", &[], 0.5, false, 8),
        ];
        let groups = group_by_branch(&sessions, &[]);
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].branch.as_deref(), Some("feat/a"));
        assert!((groups[0].cost_usd - 3.0).abs() < 1e-9);
        assert_eq!(groups[0].agents, ["claude-code", "codex"]);
        assert_eq!(groups[0].sessions, 2);
        assert_eq!(groups[1].branch, None);
        assert!((groups[1].cost_usd - 9.5).abs() < 1e-9);
    }

    #[test]
    fn pull_requests_attach_and_merged_summary_averages() {
        let sessions = [
            session("claude-code", &["feat/a"], 6.0, false, 9),
            session("claude-code", &["feat/b"], 2.0, true, 10),
            session("codex", &["feat/c"], 1.0, false, 11),
        ];
        let pulls = [
            pr(4, "feat/a", "MERGED"),
            pr(7, "feat/a", "MERGED"),
            pr(5, "feat/b", "MERGED"),
            pr(6, "feat/c", "OPEN"),
        ];
        let groups = group_by_branch(&sessions, &pulls);
        let a = groups
            .iter()
            .find(|g| g.branch.as_deref() == Some("feat/a"))
            .map(|g| g.pull_request.clone());
        assert_eq!(a.flatten().map(|p| p.number), Some(7));
        let summary = merged_summary(&groups);
        assert_eq!(summary.merged, 2);
        assert!((summary.cost_usd - 8.0).abs() < 1e-9);
        assert_eq!(summary.per_pr_usd.map(|v| (v * 100.0).round()), Some(400.0));
        assert_eq!(summary.basis, TrustLevel::Unknown);
    }

    #[test]
    fn gh_output_parses_and_rejects_garbage() {
        let json = r#"[{"number":3,"title":"feat: x","state":"MERGED","url":"https://github.com/o/r/pull/3","headRefName":"feat/x"},{"number":4,"title":"t","state":"OPEN","url":"javascript:alert(1)","headRefName":"y"}]"#;
        let pulls = parse_pull_requests(json);
        assert_eq!(pulls.len(), 1);
        assert_eq!(pulls[0].head_ref_name, "feat/x");
        assert!(parse_pull_requests("not json").is_empty());
    }
}
