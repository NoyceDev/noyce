//! Cost per commit: each commit is charged with the project's agent usage since the previous
//! commit (SPEC 3.8). Pure: callers supply commits from git and usage from the store.

use chrono::{DateTime, Duration, Utc};
use serde::Serialize;

use crate::TrustLevel;

/// How far before the oldest listed commit its usage window reaches.
pub const FIRST_COMMIT_LOOKBACK_HOURS: i64 = 12;

/// One commit as read from `git log`.
#[derive(Debug, Clone)]
pub struct Commit {
    /// Full commit hash.
    pub sha: String,
    /// Committer time.
    pub committed_at: DateTime<Utc>,
    /// First line of the message; shown locally, never persisted.
    pub subject: String,
}

/// One usage record of the project.
#[derive(Debug, Clone, Copy)]
pub struct UsageTick {
    /// When the turn was recorded.
    pub at: DateTime<Utc>,
    /// Tokens billed for the turn.
    pub tokens: u64,
    /// Cost in USD; ignored when `priced` is false.
    pub cost_usd: f64,
    /// Whether the turn had a known price.
    pub priced: bool,
}

/// Usage charged to one commit.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct CommitCost {
    /// Full commit hash.
    pub sha: String,
    /// Committer time.
    pub committed_at: DateTime<Utc>,
    /// First line of the message.
    pub subject: String,
    /// Agent turns in the window.
    pub turns: u64,
    /// Tokens in the window.
    pub tokens: u64,
    /// Priced cost in the window.
    pub cost_usd: f64,
    /// `estimated` when every turn was priced, `unknown` when some were not.
    pub basis: TrustLevel,
}

/// Charges each commit with the usage after the previous commit and up to its own time.
/// Returns newest first. Usage before the window of the oldest commit is ignored.
#[must_use]
pub fn attribute_commit_costs(mut commits: Vec<Commit>, usage: &[UsageTick]) -> Vec<CommitCost> {
    commits.sort_by_key(|c| c.committed_at);
    let mut start = commits
        .first()
        .map(|c| c.committed_at - Duration::hours(FIRST_COMMIT_LOOKBACK_HOURS));
    let mut out = Vec::with_capacity(commits.len());
    for commit in commits {
        let from = start.unwrap_or(commit.committed_at);
        let (mut turns, mut tokens, mut cost, mut unpriced) = (0u64, 0u64, 0.0f64, false);
        for tick in usage
            .iter()
            .filter(|t| t.at > from && t.at <= commit.committed_at)
        {
            turns += 1;
            tokens += tick.tokens;
            if tick.priced {
                cost += tick.cost_usd;
            } else {
                unpriced = true;
            }
        }
        start = Some(commit.committed_at);
        out.push(CommitCost {
            sha: commit.sha,
            committed_at: commit.committed_at,
            subject: commit.subject,
            turns,
            tokens,
            cost_usd: cost,
            basis: if unpriced {
                TrustLevel::Unknown
            } else {
                TrustLevel::Estimated
            },
        });
    }
    out.reverse();
    out
}

/// Parses `git log --format=%H%x1f%cI%x1f%s` output; malformed lines are skipped.
#[must_use]
pub fn parse_git_log(text: &str) -> Vec<Commit> {
    text.lines()
        .filter_map(|line| {
            let mut parts = line.trim_end_matches('\r').splitn(3, '\u{1f}');
            let sha = parts.next()?;
            let at = DateTime::parse_from_rfc3339(parts.next()?).ok()?;
            let subject = parts.next().unwrap_or_default();
            (sha.len() >= 7 && sha.bytes().all(|b| b.is_ascii_hexdigit())).then(|| Commit {
                sha: sha.to_owned(),
                committed_at: at.with_timezone(&Utc),
                subject: subject.chars().take(200).collect(),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(minutes: i64) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339("2026-11-28T10:00:00Z")
            .map(|t| t.with_timezone(&Utc))
            .unwrap_or_default()
            + Duration::minutes(minutes)
    }

    fn tick(minutes: i64, cost: f64, priced: bool) -> UsageTick {
        UsageTick {
            at: at(minutes),
            tokens: 100,
            cost_usd: cost,
            priced,
        }
    }

    fn commit(sha: &str, minutes: i64) -> Commit {
        Commit {
            sha: sha.to_owned(),
            committed_at: at(minutes),
            subject: format!("commit {sha}"),
        }
    }

    #[test]
    fn usage_between_commits_goes_to_the_later_commit() {
        let usage = [
            tick(-30, 1.0, true),
            tick(5, 2.0, true),
            tick(15, 0.5, true),
            tick(40, 9.0, true),
        ];
        let costs =
            attribute_commit_costs(vec![commit("bbbbbbb", 20), commit("aaaaaaa", 0)], &usage);
        assert_eq!(costs[0].sha, "bbbbbbb");
        assert!((costs[0].cost_usd - 2.5).abs() < 1e-9);
        assert_eq!(costs[0].turns, 2);
        assert!((costs[1].cost_usd - 1.0).abs() < 1e-9);
        assert_eq!(costs[1].basis, TrustLevel::Estimated);
    }

    #[test]
    fn unpriced_turns_mark_the_commit_unknown() {
        let costs = attribute_commit_costs(
            vec![commit("aaaaaaa", 0)],
            &[tick(-5, 1.0, true), tick(-4, 0.0, false)],
        );
        assert_eq!(costs[0].basis, TrustLevel::Unknown);
        assert!((costs[0].cost_usd - 1.0).abs() < 1e-9);
        assert_eq!(costs[0].tokens, 200);
    }

    #[test]
    fn parses_git_log_and_skips_bad_lines() {
        let text = "0123456789abcdef\u{1f}2026-11-28T10:00:00+05:00\u{1f}feat: x\r\nnot a line\nzzzzzzz\u{1f}2026-11-28T10:00:00Z\u{1f}bad sha\n";
        let commits = parse_git_log(text);
        assert_eq!(commits.len(), 1);
        assert_eq!(commits[0].subject, "feat: x");
        assert_eq!(commits[0].committed_at, at(-300));
    }
}
