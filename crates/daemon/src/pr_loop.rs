//! PR loop: provider-neutral forge inspection, CI check log trimming,
//! fix prompt generation, diff-based commit/PR drafting, stacked PRs,
//! and opt-in CI failure watching.

use crate::worktree_session::{self, WorktreeRecord};
use noyce_store::Database;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::path::Path;
use std::pin::Pin;
use std::sync::Arc;
use tokio::sync::Mutex;

const WATCH_CONFIG_KEY: &str = "pr_watch_config";
const DEFAULT_MAX_LOG_LINES: usize = 60;
const DEFAULT_MAX_LOG_CHARS: usize = 4000;

/// Supported git forge kinds (provider-neutral contract).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ForgeKind {
    /// GitHub (`gh` CLI).
    Github,
    /// GitLab (`glab` CLI, planned).
    Gitlab,
    /// Bitbucket (planned).
    Bitbucket,
}

/// Normalized CI check status.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CheckState {
    /// Check passed.
    Passed,
    /// Check failed.
    Failed,
    /// Check is currently running.
    Running,
    /// Check is queued or pending.
    Pending,
    /// Check was skipped or cancelled.
    Skipped,
}

/// Single CI check item on a PR.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrCheck {
    /// Check or job name.
    pub name: String,
    /// Normalized status.
    pub state: CheckState,
    /// Raw conclusion from the forge, if any.
    pub conclusion: Option<String>,
    /// Elapsed duration in seconds, if known.
    pub duration_secs: Option<u64>,
    /// Optional URL to the check run.
    pub details_url: Option<String>,
    /// Optional run/job identifier for log retrieval.
    pub run_id: Option<String>,
}

/// Review or inline review comment on a PR.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrReviewComment {
    /// Unique identifier for the review or comment.
    pub id: String,
    /// Reviewer login.
    pub author: String,
    /// Review state (`CHANGES_REQUESTED`, `COMMENTED`, `APPROVED`).
    pub state: String,
    /// Comment text.
    pub body: String,
    /// File path for inline review comments.
    pub path: Option<String>,
    /// Line number for inline review comments.
    pub line: Option<u32>,
    /// ISO-8601 timestamp if available.
    pub submitted_at: Option<String>,
}

/// Entry in a stacked PR chain across worktrees.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StackEntry {
    /// Branch name.
    pub branch: String,
    /// Base branch this branch targets.
    pub base_branch: String,
    /// PR number if one exists.
    pub pr_number: Option<u64>,
    /// PR state (`OPEN`, `MERGED`, `CLOSED`).
    pub pr_state: Option<String>,
    /// PR URL if one exists.
    pub pr_url: Option<String>,
    /// True if this entry is the current session's branch.
    pub is_current: bool,
    /// True if the immediate parent branch's PR has been merged.
    pub parent_merged: bool,
    /// Actionable rebase hint when the parent merged.
    pub rebase_hint: Option<String>,
}

/// Full PR status returned to the PR panel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrDetails {
    /// Forge backing this PR.
    pub forge: ForgeKind,
    /// PR number.
    pub number: u64,
    /// Web URL of the PR.
    pub url: String,
    /// State (`OPEN`, `MERGED`, `CLOSED`).
    pub state: String,
    /// PR title.
    pub title: String,
    /// PR description body.
    pub body: String,
    /// Head branch name.
    pub head_branch: String,
    /// Base branch name.
    pub base_branch: String,
    /// Mergeability (`MERGEABLE`, `CONFLICTING`, `UNKNOWN`).
    pub mergeable: String,
    /// CI checks.
    pub checks: Vec<PrCheck>,
    /// Review comments and requested changes.
    pub reviews: Vec<PrReviewComment>,
}

/// Request to create a PR (optionally stacked on another worktree branch).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreatePrRequest {
    /// PR title.
    pub title: String,
    /// PR body.
    pub body: String,
    /// Target base branch (e.g. `main` or another worktree branch).
    pub base_branch: String,
    /// Whether to open as draft.
    #[serde(default)]
    pub draft: bool,
}

/// Compact summary returned after creating a PR.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreatedPr {
    /// Forge kind.
    pub forge: ForgeKind,
    /// PR number.
    pub number: Option<u64>,
    /// Web URL.
    pub url: String,
    /// Base branch.
    pub base_branch: String,
    /// Head branch.
    pub head_branch: String,
}

/// Per-file diff statistics used for drafting commit messages and PRs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffFileStat {
    /// Relative path.
    pub path: String,
    /// Lines added.
    pub added: u32,
    /// Lines deleted.
    pub deleted: u32,
    /// Short git status (`M`, `A`, `D`, `R`, `?`).
    pub status: String,
}

/// Drafted commit message and PR title/body.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DraftProposal {
    /// Editable commit message.
    pub commit_message: String,
    /// Editable PR title.
    pub pr_title: String,
    /// Editable PR description.
    pub pr_body: String,
}

/// Per-session CI auto-watch and opt-in auto-fix settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct PrWatchConfig {
    /// Notify when CI goes red.
    pub watch_enabled: bool,
    /// Automatically send fix prompt when CI goes red (opt-in, default false).
    pub auto_fix: bool,
    /// Last observed aggregate CI state (`passed`, `failed`, `running`, `none`).
    pub last_ci_state: Option<String>,
}

/// Event emitted when CI state transitions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum CiWatchEvent {
    /// No alert needed.
    None,
    /// CI went red; notify user and offer one-click fix.
    OfferFix {
        /// Names of failing checks.
        failing_checks: Vec<String>,
        /// Plain-English notification message.
        message: String,
    },
    /// CI went red and user opted into `auto_fix` for this session.
    AutoFix {
        /// Names of failing checks.
        failing_checks: Vec<String>,
        /// Ready-to-send fix prompt.
        prompt: String,
    },
}

/// Target for "Send to agent to fix".
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FixTarget {
    /// Fix all failing checks with trimmed logs.
    AllFailingChecks {
        /// Failing check items.
        checks: Vec<PrCheck>,
        /// Map from check name to trimmed failure log.
        trimmed_logs: HashMap<String, String>,
    },
    /// Address a specific review comment.
    ReviewComment(PrReviewComment),
}

/// Structured error with what went wrong, why, and how to recover.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrLoopError {
    /// Short machine code.
    pub code: String,
    /// Plain-English explanation: what went wrong, why, and how to recover.
    pub message: String,
}

impl PrLoopError {
    /// Construct a new error with what/why/recovery text.
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
        }
    }
}

/// Boxed future alias for object-safe async forge methods.
pub type ForgeFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, PrLoopError>> + Send + 'a>>;

/// Provider-neutral forge interface.
pub trait ForgeProvider: Send + Sync {
    /// Which forge this provider talks to.
    fn kind(&self) -> ForgeKind;
    /// Fetch PR status, checks, reviews, and mergeability for `branch`.
    fn pr_details<'a>(&'a self, workspace: &'a Path, branch: &'a str)
    -> ForgeFuture<'a, PrDetails>;
    /// Fetch raw failure log for a failing check.
    fn failing_check_log<'a>(
        &'a self,
        workspace: &'a Path,
        check: &'a PrCheck,
    ) -> ForgeFuture<'a, String>;
    /// Create a new PR targeting `req.base_branch`.
    fn create_pr<'a>(
        &'a self,
        workspace: &'a Path,
        head_branch: &'a str,
        req: &'a CreatePrRequest,
    ) -> ForgeFuture<'a, CreatedPr>;
    /// Merge an open PR. Only ever called after an explicit user click, or for a lead chat
    /// the user turned auto-merge on for.
    fn merge_pr<'a>(&'a self, _workspace: &'a Path, _number: u64) -> ForgeFuture<'a, ()> {
        Box::pin(async {
            Err(PrLoopError::new(
                "merge_unsupported",
                "This forge cannot merge from Noyce. Why: merging is only built for GitHub. Recovery: merge the pull request on the forge's website.",
            ))
        })
    }
    /// PR number, state and URL for every branch with a PR (open, merged or
    /// closed), keyed by head branch. Used to show the stack rebase hint.
    fn branch_pr_states<'a>(
        &'a self,
        _workspace: &'a Path,
    ) -> ForgeFuture<'a, HashMap<String, (u64, String, String)>> {
        Box::pin(async { Ok(HashMap::new()) })
    }
}

/// GitHub forge implementation backed by the installed `gh` CLI.
pub struct GitHubForge {
    /// Path or binary name of `gh`.
    pub gh_bin: String,
}

impl Default for GitHubForge {
    fn default() -> Self {
        Self {
            gh_bin: "gh".to_string(),
        }
    }
}

impl ForgeProvider for GitHubForge {
    fn kind(&self) -> ForgeKind {
        ForgeKind::Github
    }

    fn pr_details<'a>(
        &'a self,
        workspace: &'a Path,
        branch: &'a str,
    ) -> ForgeFuture<'a, PrDetails> {
        Box::pin(async move {
            let out = worktree_session::run(
                &self.gh_bin,
                workspace,
                &[
                    "pr",
                    "view",
                    branch,
                    "--json",
                    "number,url,state,title,body,headRefName,baseRefName,mergeable,statusCheckRollup,reviews,comments",
                ],
            )
            .await
            .map_err(|err| {
                PrLoopError::new(
                    "forge_unavailable",
                    format!(
                        "Could not read PR status for branch '{branch}': {err}. Why: the GitHub CLI (gh) could not run in this workspace. Recovery: install gh and run 'gh auth login', then refresh."
                    ),
                )
            })?;

            if !out.ok {
                let stderr = out.stderr.trim().to_string();
                if stderr
                    .to_ascii_lowercase()
                    .contains("no pull requests found")
                {
                    return Err(PrLoopError::new(
                        "pr_not_found",
                        format!(
                            "No open pull request found for branch '{branch}'. Why: this branch does not have an associated PR on GitHub yet. Recovery: use Draft PR below to create one."
                        ),
                    ));
                }
                return Err(PrLoopError::new(
                    "forge_error",
                    format!(
                        "Could not load pull request for '{branch}': {stderr}. Why: gh returned an error. Recovery: verify 'gh auth status' and your remote repository permissions, then retry."
                    ),
                ));
            }

            parse_github_pr_json(out.stdout.as_bytes(), branch)
        })
    }

    fn failing_check_log<'a>(
        &'a self,
        workspace: &'a Path,
        check: &'a PrCheck,
    ) -> ForgeFuture<'a, String> {
        Box::pin(async move {
            let Some(run_id) = check.run_id.as_deref().filter(|s| is_valid_run_id(s)) else {
                return Err(PrLoopError::new(
                    "missing_run_id",
                    format!(
                        "Could not fetch log for check '{}': no valid run ID is attached. Why: the check did not expose a GitHub Actions run URL, or the ID was not a number. Recovery: open the check URL in your browser or paste the failure snippet into chat.",
                        check.name
                    ),
                ));
            };
            let out = worktree_session::run(
                &self.gh_bin,
                workspace,
                &["run", "view", run_id, "--log-failed"],
            )
            .await
            .map_err(|err| {
                PrLoopError::new(
                    "log_fetch_failed",
                    format!(
                        "Could not fetch log for check '{}': {err}. Why: gh run view failed to execute. Recovery: check your network connection and 'gh auth status', then retry.",
                        check.name
                    ),
                )
            })?;
            if !out.ok {
                let stderr = out.stderr.trim().to_string();
                return Err(PrLoopError::new(
                    "log_fetch_failed",
                    format!(
                        "Could not fetch failed log for check '{}': {stderr}. Why: GitHub did not return logs for run {run_id}. Recovery: wait for the run to finish or open the details link directly.",
                        check.name
                    ),
                ));
            }
            Ok(out.stdout)
        })
    }

    fn branch_pr_states<'a>(
        &'a self,
        workspace: &'a Path,
    ) -> ForgeFuture<'a, HashMap<String, (u64, String, String)>> {
        Box::pin(async move {
            let out = worktree_session::run(
                &self.gh_bin,
                workspace,
                &["pr", "list", "--state", "all", "--limit", "100", "--json", "headRefName,state,number,url"],
            )
            .await
            .map_err(|err| {
                PrLoopError::new(
                    "forge_unavailable",
                    format!("Could not list pull requests: {err}. Why: gh could not run. Recovery: install gh and run 'gh auth login'."),
                )
            })?;
            if !out.ok {
                return Err(PrLoopError::new(
                    "forge_error",
                    format!(
                        "Could not list pull requests: {}. Why: gh returned an error. Recovery: verify 'gh auth status', then refresh.",
                        out.stderr.trim()
                    ),
                ));
            }
            Ok(parse_pr_list_json(&out.stdout))
        })
    }

    fn merge_pr<'a>(&'a self, workspace: &'a Path, number: u64) -> ForgeFuture<'a, ()> {
        Box::pin(async move {
            let number = number.to_string();
            let out = worktree_session::run(
                &self.gh_bin,
                workspace,
                &["pr", "merge", number.as_str(), "--squash"],
            )
            .await
            .map_err(|err| {
                PrLoopError::new(
                    "pr_merge_failed",
                    format!(
                        "Could not merge pull request #{number}: {err}. Why: the GitHub CLI (gh) could not run. Recovery: install gh and run 'gh auth login', then press Merge again."
                    ),
                )
            })?;
            if out.ok {
                Ok(())
            } else {
                Err(PrLoopError::new(
                    "pr_merge_failed",
                    format!(
                        "Pull request #{number} was not merged: {}. Why: GitHub refused it (failing required checks, a review requirement or a conflict). Recovery: fix that on the pull request, then press Merge again.",
                        out.stderr.lines().last().unwrap_or("no reason given")
                    ),
                ))
            }
        })
    }

    fn create_pr<'a>(
        &'a self,
        workspace: &'a Path,
        head_branch: &'a str,
        req: &'a CreatePrRequest,
    ) -> ForgeFuture<'a, CreatedPr> {
        Box::pin(async move {
            let mut args = vec![
                "pr",
                "create",
                "--title",
                req.title.as_str(),
                "--body",
                req.body.as_str(),
                "--base",
                req.base_branch.as_str(),
                "--head",
                head_branch,
            ];
            if req.draft {
                args.push("--draft");
            }
            let out = worktree_session::run(&self.gh_bin, workspace, &args)
                .await
                .map_err(|err| {
                    PrLoopError::new(
                        "pr_create_failed",
                        format!(
                            "Could not create pull request for '{head_branch}': {err}. Why: gh pr create could not run. Recovery: verify 'gh auth status' and push the branch first."
                        ),
                    )
                })?;
            if !out.ok {
                let stderr = out.stderr.trim().to_string();
                return Err(PrLoopError::new(
                    "pr_create_failed",
                    format!(
                        "Could not create pull request targeting '{}': {stderr}. Why: GitHub rejected the PR creation request. Recovery: ensure both '{}' and '{}' are pushed to origin and try again.",
                        req.base_branch, head_branch, req.base_branch
                    ),
                ));
            }
            let url = out.stdout.trim().to_string();
            let number = pr_number_from_url(&url);
            Ok(CreatedPr {
                forge: ForgeKind::Github,
                number,
                url,
                base_branch: req.base_branch.clone(),
                head_branch: head_branch.to_string(),
            })
        })
    }
}

/// Parse `gh pr list --json headRefName,state,number,url` into a map.
pub fn parse_pr_list_json(raw: &str) -> HashMap<String, (u64, String, String)> {
    let mut map = HashMap::new();
    let Ok(Value::Array(items)) = serde_json::from_str::<Value>(raw) else {
        return map;
    };
    for item in items {
        let Some(head) = item.get("headRefName").and_then(Value::as_str) else {
            continue;
        };
        let number = item.get("number").and_then(Value::as_u64).unwrap_or(0);
        let state = item
            .get("state")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let url = item
            .get("url")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        map.entry(head.to_string()).or_insert((number, state, url));
    }
    map
}

fn norm_path(p: &str) -> String {
    p.replace('\\', "/")
        .trim_end_matches('/')
        .to_ascii_lowercase()
}

/// Keep only worktree records that belong to the repository containing
/// `workspace` (the workspace may be the repo itself or one of its worktrees).
pub(crate) fn records_for_repo(
    records: Vec<WorktreeRecord>,
    workspace: &str,
    repo_top: &str,
) -> Vec<WorktreeRecord> {
    let ws = norm_path(workspace);
    let top = norm_path(repo_top);
    let repo = records
        .iter()
        .find(|r| norm_path(&r.path) == ws || norm_path(&r.path) == top)
        .map(|r| norm_path(&r.repo))
        .unwrap_or(top);
    records
        .into_iter()
        .filter(|r| norm_path(&r.repo) == repo || norm_path(&r.path) == repo)
        .collect()
}

/// Extract the PR number from the URL printed by `gh pr create`. Returns
/// `None` rather than a fake `0` when the URL does not end in a number.
pub fn pr_number_from_url(url: &str) -> Option<u64> {
    url.trim()
        .trim_end_matches('/')
        .rsplit('/')
        .next()?
        .parse::<u64>()
        .ok()
}

/// GitHub Actions run IDs are all digits. Anything else (for example
/// `--repo=x`) would be read by `gh` as a flag, so refuse it.
pub fn is_valid_run_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 20 && id.bytes().all(|b| b.is_ascii_digit())
}

/// Parse `gh pr view --json ...` bytes into `PrDetails`.
pub fn parse_github_pr_json(bytes: &[u8], fallback_branch: &str) -> Result<PrDetails, PrLoopError> {
    let val: Value = serde_json::from_slice(bytes).map_err(|err| {
        PrLoopError::new(
            "forge_parse_error",
            format!(
                "Could not parse PR response from GitHub: {err}. Why: gh returned unexpected JSON. Recovery: update gh CLI and refresh."
            ),
        )
    })?;

    let number = val.get("number").and_then(Value::as_u64).unwrap_or(0);
    let url = val
        .get("url")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let state = val
        .get("state")
        .and_then(Value::as_str)
        .unwrap_or("OPEN")
        .to_string();
    let title = val
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let body = val
        .get("body")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let head_branch = val
        .get("headRefName")
        .and_then(Value::as_str)
        .unwrap_or(fallback_branch)
        .to_string();
    let base_branch = val
        .get("baseRefName")
        .and_then(Value::as_str)
        .unwrap_or("main")
        .to_string();
    let mergeable = val
        .get("mergeable")
        .and_then(Value::as_str)
        .unwrap_or("UNKNOWN")
        .to_string();

    let mut checks = Vec::new();
    if let Some(arr) = val.get("statusCheckRollup").and_then(Value::as_array) {
        for item in arr {
            let name = item
                .get("name")
                .or_else(|| item.get("context"))
                .and_then(Value::as_str)
                .unwrap_or("check")
                .to_string();
            let raw_status = item
                .get("status")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_ascii_uppercase();
            let conclusion = item
                .get("conclusion")
                .or_else(|| item.get("state"))
                .and_then(Value::as_str)
                .map(str::to_string);
            let state = normalize_check_state(&raw_status, conclusion.as_deref());
            let details_url = item
                .get("detailsUrl")
                .or_else(|| item.get("targetUrl"))
                .and_then(Value::as_str)
                .map(str::to_string);
            let run_id = details_url.as_deref().and_then(extract_github_run_id);
            let duration_secs = parse_duration_secs(
                item.get("startedAt").and_then(Value::as_str),
                item.get("completedAt").and_then(Value::as_str),
            );
            checks.push(PrCheck {
                name,
                state,
                conclusion,
                duration_secs,
                details_url,
                run_id,
            });
        }
    }

    let mut reviews = Vec::new();
    if let Some(arr) = val.get("reviews").and_then(Value::as_array) {
        for (idx, item) in arr.iter().enumerate() {
            let author = item
                .get("author")
                .and_then(|a| a.get("login"))
                .and_then(Value::as_str)
                .unwrap_or("reviewer")
                .to_string();
            let rstate = item
                .get("state")
                .and_then(Value::as_str)
                .unwrap_or("COMMENTED")
                .to_string();
            let rbody = item
                .get("body")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            if rbody.is_empty() && rstate != "CHANGES_REQUESTED" {
                continue;
            }
            let id = item
                .get("id")
                .and_then(Value::as_str)
                .map(str::to_string)
                .unwrap_or_else(|| format!("review-{idx}"));
            let submitted_at = item
                .get("submittedAt")
                .and_then(Value::as_str)
                .map(str::to_string);
            reviews.push(PrReviewComment {
                id,
                author,
                state: rstate,
                body: rbody,
                path: item.get("path").and_then(Value::as_str).map(str::to_string),
                line: item
                    .get("line")
                    .and_then(Value::as_u64)
                    .and_then(|n| u32::try_from(n).ok()),
                submitted_at,
            });
        }
    }

    Ok(PrDetails {
        forge: ForgeKind::Github,
        number,
        url,
        state,
        title,
        body,
        head_branch,
        base_branch,
        mergeable,
        checks,
        reviews,
    })
}

pub(crate) fn normalize_check_state(status: &str, conclusion: Option<&str>) -> CheckState {
    if matches!(status, "IN_PROGRESS" | "RUNNING") {
        return CheckState::Running;
    }
    if matches!(status, "QUEUED" | "PENDING" | "WAITING") {
        return CheckState::Pending;
    }
    match conclusion.unwrap_or("").to_ascii_uppercase().as_str() {
        "SUCCESS" | "NEUTRAL" => CheckState::Passed,
        "FAILURE" | "ERROR" | "TIMED_OUT" | "ACTION_REQUIRED" | "STARTUP_FAILURE" => {
            CheckState::Failed
        }
        "SKIPPED" | "CANCELLED" | "STALE" => CheckState::Skipped,
        "PENDING" => CheckState::Pending,
        _ => {
            if status == "COMPLETED" {
                CheckState::Passed
            } else {
                CheckState::Pending
            }
        }
    }
}

fn extract_github_run_id(url: &str) -> Option<String> {
    let marker = "/actions/runs/";
    let idx = url.find(marker)?;
    let rest = &url[idx + marker.len()..];
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() {
        None
    } else {
        Some(digits)
    }
}

pub(crate) fn parse_duration_secs(started: Option<&str>, completed: Option<&str>) -> Option<u64> {
    let s = chrono::DateTime::parse_from_rfc3339(started?).ok()?;
    let c = chrono::DateTime::parse_from_rfc3339(completed?).ok()?;
    let diff = (c - s).num_seconds();
    u64::try_from(diff.max(0)).ok()
}

/// Strip ANSI escape codes and trim a failing check log to the relevant failure lines.
pub fn trim_failure_log(raw: &str, max_lines: usize, max_chars: usize) -> String {
    let cleaned = strip_ansi(raw);
    let lines: Vec<&str> = cleaned.lines().collect();
    if lines.is_empty() {
        return String::new();
    }

    let keywords = [
        "error",
        "failed",
        "fail ",
        "panic",
        "assertion",
        "exception",
        "exit code",
        "test result: failed",
        "not ok",
    ];
    let mut match_indices = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        let lower = line.to_ascii_lowercase();
        if keywords.iter().any(|kw| lower.contains(kw)) {
            match_indices.push(i);
        }
    }

    let selected: Vec<&str> = if match_indices.is_empty() {
        let start = lines.len().saturating_sub(max_lines);
        lines[start..].to_vec()
    } else {
        let mut keep = vec![false; lines.len()];
        for idx in match_indices {
            let lo = idx.saturating_sub(2);
            let hi = (idx + 3).min(lines.len());
            for flag in &mut keep[lo..hi] {
                *flag = true;
            }
        }
        let mut collected: Vec<&str> = lines
            .iter()
            .enumerate()
            .filter_map(|(i, l)| if keep[i] { Some(*l) } else { None })
            .collect();
        if collected.len() > max_lines {
            let start = collected.len() - max_lines;
            collected = collected[start..].to_vec();
        }
        collected
    };

    let mut out = selected.join("\n");
    if out.len() > max_chars {
        let cut = out.len() - max_chars;
        let boundary = out
            .char_indices()
            .map(|(i, _)| i)
            .find(|&i| i >= cut)
            .unwrap_or(0);
        out = format!("... (trimmed)\n{}", &out[boundary..]);
    }
    out.trim().to_string()
}

fn strip_ansi(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' && chars.peek() == Some(&'[') {
            let _ = chars.next();
            for next in chars.by_ref() {
                if ('@'..='~').contains(&next) {
                    break;
                }
            }
            continue;
        }
        out.push(c);
    }
    out
}

/// Build a plain, actionable prompt to send to the session's agent.
pub fn build_fix_prompt(branch: &str, pr_number: Option<u64>, target: &FixTarget) -> String {
    let pr_ref = pr_number
        .map(|n| format!("PR #{n} on branch `{branch}`"))
        .unwrap_or_else(|| format!("branch `{branch}`"));
    match target {
        FixTarget::ReviewComment(comment) => {
            let loc = match (&comment.path, comment.line) {
                (Some(p), Some(l)) => format!(" at `{p}:{l}`"),
                (Some(p), None) => format!(" in `{p}`"),
                _ => String::new(),
            };
            format!(
                "Address this review feedback on {pr_ref} from @{}{loc} ({}):\n\n{}\n\nMake the fix, verify tests pass, and summarize what changed.",
                comment.author, comment.state, comment.body
            )
        }
        FixTarget::AllFailingChecks {
            checks,
            trimmed_logs,
        } => {
            let mut out = format!(
                "Fix the failing CI checks on {pr_ref}. Inspect the root cause, apply the fix, and re-run the relevant local checks.\n"
            );
            for check in checks {
                out.push_str(&format!("\n- Check: {}", check.name));
                if let Some(url) = &check.details_url {
                    out.push_str(&format!(" ({url})"));
                }
                if let Some(log) = trimmed_logs.get(&check.name).filter(|l| !l.is_empty()) {
                    out.push_str(&format!("\n```text\n{log}\n```"));
                }
            }
            out
        }
    }
}

/// Deterministically draft a plain commit message and PR title/body from diff stats.
/// Contains zero AI attribution.
pub fn draft_commit_and_pr(
    branch: &str,
    files: &[DiffFileStat],
    recent_commits: &[String],
) -> DraftProposal {
    let clean_branch = branch
        .trim_start_matches("feat/")
        .trim_start_matches("fix/")
        .trim_start_matches("chore/")
        .trim_start_matches("docs/")
        .replace(['-', '_'], " ");

    let prefix = if branch.starts_with("fix/") {
        "fix"
    } else if branch.starts_with("docs/") {
        "docs"
    } else if branch.starts_with("chore/") {
        "chore"
    } else {
        "feat"
    };

    let scope = infer_scope(files);
    let subject = if !clean_branch.trim().is_empty() {
        clean_branch.trim().to_string()
    } else if let Some(first) = recent_commits.first() {
        first.trim().to_string()
    } else if let Some(first) = files.first() {
        format!("update {}", first.path)
    } else {
        "update workspace changes".to_string()
    };

    let commit_message = match scope {
        Some(sc) => format!("{prefix}({sc}): {subject}"),
        None => format!("{prefix}: {subject}"),
    };

    let pr_title = commit_message.clone();

    let total_added: u32 = files.iter().map(|f| f.added).sum();
    let total_deleted: u32 = files.iter().map(|f| f.deleted).sum();
    let mut body = String::from("## Summary\n");
    if files.is_empty() {
        body.push_str("- Changes on branch `");
        body.push_str(branch);
        body.push_str("`.\n");
    } else {
        body.push_str(&format!(
            "- {} file(s) changed (+{} / -{}).\n",
            files.len(),
            total_added,
            total_deleted
        ));
        for f in files.iter().take(12) {
            body.push_str(&format!(
                "- `{}` ({}, +{} / -{})\n",
                f.path, f.status, f.added, f.deleted
            ));
        }
        if files.len() > 12 {
            body.push_str(&format!("- ... and {} more file(s).\n", files.len() - 12));
        }
    }
    if !recent_commits.is_empty() {
        body.push_str("\n## Commits\n");
        for c in recent_commits.iter().take(10) {
            body.push_str(&format!("- {c}\n"));
        }
    }

    DraftProposal {
        commit_message,
        pr_title,
        pr_body: body.trim_end().to_string(),
    }
}

fn infer_scope(files: &[DiffFileStat]) -> Option<String> {
    let mut scopes = HashSet::new();
    for f in files {
        let parts: Vec<&str> = f.path.split('/').collect();
        if parts.len() >= 2 && (parts[0] == "crates" || parts[0] == "apps") {
            scopes.insert(parts[1].to_string());
        } else if !parts.is_empty() {
            scopes.insert(parts[0].to_string());
        }
    }
    if scopes.len() == 1 {
        scopes.into_iter().next()
    } else {
        None
    }
}

/// Input node for computing a stacked PR chain across worktrees.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StackNodeInput {
    /// Branch name.
    pub branch: String,
    /// Base branch name.
    pub base_branch: String,
    /// PR number if known.
    pub pr_number: Option<u64>,
    /// PR state if known.
    pub pr_state: Option<String>,
    /// PR URL if known.
    pub pr_url: Option<String>,
}

/// Order worktree branches into a parent-to-child stack and emit rebase hints
/// whenever a parent PR has merged.
pub fn compute_pr_stack(current_branch: &str, nodes: &[StackNodeInput]) -> Vec<StackEntry> {
    if nodes.is_empty() {
        return Vec::new();
    }
    let by_branch: HashMap<&str, &StackNodeInput> =
        nodes.iter().map(|n| (n.branch.as_str(), n)).collect();

    // Find roots: nodes whose base_branch is not in `by_branch`.
    let mut ordered: Vec<&StackNodeInput> = Vec::with_capacity(nodes.len());
    let mut visited: HashSet<&str> = HashSet::new();

    let mut roots: Vec<&StackNodeInput> = nodes
        .iter()
        .filter(|n| !by_branch.contains_key(n.base_branch.as_str()))
        .collect();
    roots.sort_by(|a, b| a.branch.cmp(&b.branch));

    for root in roots {
        let mut stack = vec![root];
        while let Some(cur) = stack.pop() {
            if !visited.insert(cur.branch.as_str()) {
                continue;
            }
            ordered.push(cur);
            let mut children: Vec<&StackNodeInput> = nodes
                .iter()
                .filter(|n| n.base_branch == cur.branch && !visited.contains(n.branch.as_str()))
                .collect();
            children.sort_by(|a, b| b.branch.cmp(&a.branch));
            stack.extend(children);
        }
    }
    // Append any remaining cyclic/orphan nodes deterministically.
    for n in nodes {
        if visited.insert(n.branch.as_str()) {
            ordered.push(n);
        }
    }

    ordered
        .into_iter()
        .map(|n| {
            let parent = by_branch.get(n.base_branch.as_str()).copied();
            let parent_merged = parent
                .and_then(|p| p.pr_state.as_deref())
                .is_some_and(|s| s.eq_ignore_ascii_case("MERGED"));
            let rebase_hint = if parent_merged {
                let target_base = parent.map(|p| p.base_branch.as_str()).unwrap_or("main");
                let parent_ref = parent
                    .and_then(|p| p.pr_number)
                    .map(|num| format!("PR #{num} ({})", n.base_branch))
                    .unwrap_or_else(|| n.base_branch.clone());
                Some(format!(
                    "Parent {parent_ref} merged. Rebase '{}' onto '{}' and update the PR base.",
                    n.branch, target_base
                ))
            } else {
                None
            };
            StackEntry {
                branch: n.branch.clone(),
                base_branch: n.base_branch.clone(),
                pr_number: n.pr_number,
                pr_state: n.pr_state.clone(),
                pr_url: n.pr_url.clone(),
                is_current: n.branch == current_branch,
                parent_merged,
                rebase_hint,
            }
        })
        .collect()
}

/// Summarize aggregate CI state across checks.
pub fn aggregate_ci_state(checks: &[PrCheck]) -> &'static str {
    if checks.is_empty() {
        return "none";
    }
    if checks.iter().any(|c| c.state == CheckState::Failed) {
        return "failed";
    }
    if checks
        .iter()
        .any(|c| matches!(c.state, CheckState::Running | CheckState::Pending))
    {
        return "running";
    }
    "passed"
}

/// Evaluate whether a CI state transition should notify or auto-fix.
/// Never auto-fixes unless `cfg.auto_fix` is explicitly enabled.
pub fn evaluate_ci_transition(
    branch: &str,
    pr_number: Option<u64>,
    checks: &[PrCheck],
    cfg: &PrWatchConfig,
) -> CiWatchEvent {
    if !cfg.watch_enabled {
        return CiWatchEvent::None;
    }
    let current = aggregate_ci_state(checks);
    if current != "failed" {
        return CiWatchEvent::None;
    }
    if cfg.last_ci_state.as_deref() == Some("failed") {
        return CiWatchEvent::None;
    }
    let failing: Vec<PrCheck> = checks
        .iter()
        .filter(|c| c.state == CheckState::Failed)
        .cloned()
        .collect();
    let names: Vec<String> = failing.iter().map(|c| c.name.clone()).collect();
    if cfg.auto_fix {
        let prompt = build_fix_prompt(
            branch,
            pr_number,
            &FixTarget::AllFailingChecks {
                checks: failing,
                trimmed_logs: HashMap::new(),
            },
        );
        CiWatchEvent::AutoFix {
            failing_checks: names,
            prompt,
        }
    } else {
        CiWatchEvent::OfferFix {
            message: format!(
                "CI failed on '{}' ({}). Click 'Fix failing checks' to send the failure details to the agent.",
                branch,
                names.join(", ")
            ),
            failing_checks: names,
        }
    }
}

/// Load watch configs from `desktop_preferences`.
pub fn load_watch_configs(db: &Database) -> HashMap<String, PrWatchConfig> {
    db.conn_query_pref(WATCH_CONFIG_KEY)
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

/// Save watch configs to `desktop_preferences`.
pub fn save_watch_configs(
    db: &Database,
    configs: &HashMap<String, PrWatchConfig>,
) -> Result<(), PrLoopError> {
    let encoded = serde_json::to_string(configs).map_err(|err| {
        PrLoopError::new(
            "watch_save_failed",
            format!(
                "Could not save PR watch settings: {err}. Why: serialization failed. Recovery: retry saving the setting."
            ),
        )
    })?;
    db.conn_execute_pref(WATCH_CONFIG_KEY, &encoded)
        .map_err(|err| {
            PrLoopError::new(
                "watch_save_failed",
                format!(
                    "Could not save PR watch settings: {err}. Why: local SQLite write failed. Recovery: check disk space and retry."
                ),
            )
        })
}

/// Handle `pr_loop_*` commands from `POST /api/v1/command` and Remote.
pub async fn remote_command(db: &Arc<Mutex<Database>>, request: &Value) -> Value {
    let kind = request.get("type").and_then(Value::as_str).unwrap_or("");
    let forge = GitHubForge::default();
    match kind {
        "pr_loop_status" => handle_status(db, &forge, request).await,
        "pr_loop_check_log" => handle_check_log(&forge, request).await,
        "pr_loop_draft" => handle_draft(db, request).await,
        "pr_loop_create_stacked" => handle_create_stacked(&forge, request).await,
        "pr_loop_watch_config" => handle_watch_config(db, request).await,
        "pr_loop_build_fix_prompt" => handle_build_fix_prompt(request),
        _ => json!({
            "type": "error",
            "code": "unknown_pr_loop_command",
            "message": format!("Unknown PR loop command '{kind}'. Recovery: update the client and retry.")
        }),
    }
}

async fn handle_status(
    db: &Arc<Mutex<Database>>,
    forge: &dyn ForgeProvider,
    request: &Value,
) -> Value {
    let workspace = request
        .get("workspace")
        .and_then(Value::as_str)
        .unwrap_or("");
    let session_id = request
        .get("session_id")
        .and_then(Value::as_str)
        .unwrap_or("");
    if workspace.is_empty() {
        return json!({
            "type": "pr_loop_status",
            "ok": false,
            "error": PrLoopError::new(
                "missing_workspace",
                "Could not inspect PR status: no workspace folder is attached to this chat. Why: the session has no repository path. Recovery: open a chat in a git repository."
            )
        });
    }
    let ws = Path::new(workspace);
    let branch = match current_git_branch(ws).await {
        Ok(b) => b,
        Err(err) => {
            return json!({
                "type": "pr_loop_status",
                "ok": false,
                "error": err
            });
        }
    };

    let repo_top = worktree_session::run("git", ws, &["rev-parse", "--show-toplevel"])
        .await
        .ok()
        .filter(|o| o.ok)
        .map(|o| o.stdout.trim().to_string())
        .unwrap_or_else(|| workspace.to_string());
    let worktree_records = records_for_repo(load_all_worktree_records(), workspace, &repo_top);
    let worktree_branches: Vec<String> =
        worktree_records.iter().map(|r| r.branch.clone()).collect();

    let pr_result = forge.pr_details(ws, &branch).await;
    let mut pr_states = forge.branch_pr_states(ws).await.unwrap_or_default();
    if let Ok(pr) = &pr_result {
        pr_states.insert(
            pr.head_branch.clone(),
            (pr.number, pr.state.clone(), pr.url.clone()),
        );
    }
    let stack_inputs: Vec<StackNodeInput> = worktree_records
        .iter()
        .map(|r| {
            let (pr_number, pr_state, pr_url) = match pr_states.get(&r.branch) {
                Some((n, st, url)) => (Some(*n), Some(st.clone()), Some(url.clone())),
                None => (None, None, None),
            };
            StackNodeInput {
                branch: r.branch.clone(),
                base_branch: r.base_branch.clone(),
                pr_number,
                pr_state,
                pr_url,
            }
        })
        .collect();
    let stack = compute_pr_stack(&branch, &stack_inputs);

    let (watch_config, watch_event) = {
        let guard = db.lock().await;
        let mut all = load_watch_configs(&guard);
        let cfg = all.get(session_id).cloned().unwrap_or_default();
        let event = match &pr_result {
            Ok(pr) => {
                let ev = evaluate_ci_transition(&branch, Some(pr.number), &pr.checks, &cfg);
                let mut updated = cfg.clone();
                updated.last_ci_state = Some(aggregate_ci_state(&pr.checks).to_string());
                if !session_id.is_empty() {
                    all.insert(session_id.to_string(), updated);
                    let _ = save_watch_configs(&guard, &all);
                }
                ev
            }
            Err(_) => CiWatchEvent::None,
        };
        (cfg, event)
    };

    match pr_result {
        Ok(pr) => json!({
            "type": "pr_loop_status",
            "ok": true,
            "branch": branch,
            "pr": pr,
            "stack": stack,
            "worktree_branches": worktree_branches,
            "watch": watch_config,
            "watch_event": watch_event,
        }),
        Err(err) => json!({
            "type": "pr_loop_status",
            "ok": false,
            "branch": branch,
            "pr": null,
            "stack": stack,
            "worktree_branches": worktree_branches,
            "watch": watch_config,
            "watch_event": CiWatchEvent::None,
            "error": err,
        }),
    }
}

async fn handle_check_log(forge: &dyn ForgeProvider, request: &Value) -> Value {
    let workspace = request
        .get("workspace")
        .and_then(Value::as_str)
        .unwrap_or("");
    let check: PrCheck = match request
        .get("check")
        .cloned()
        .and_then(|v| serde_json::from_value(v).ok())
    {
        Some(c) => c,
        None => {
            return json!({
                "type": "pr_loop_check_log",
                "ok": false,
                "error": PrLoopError::new(
                    "invalid_check",
                    "Could not fetch check log: missing check details. Recovery: refresh the PR panel and select a failing check."
                )
            });
        }
    };
    match forge.failing_check_log(Path::new(workspace), &check).await {
        Ok(raw) => {
            let trimmed = trim_failure_log(&raw, DEFAULT_MAX_LOG_LINES, DEFAULT_MAX_LOG_CHARS);
            json!({
                "type": "pr_loop_check_log",
                "ok": true,
                "check_name": check.name,
                "log": trimmed,
            })
        }
        Err(err) => json!({
            "type": "pr_loop_check_log",
            "ok": false,
            "check_name": check.name,
            "error": err,
        }),
    }
}

async fn handle_draft(db: &Arc<Mutex<Database>>, request: &Value) -> Value {
    let workspace = request
        .get("workspace")
        .and_then(Value::as_str)
        .unwrap_or("");
    if workspace.is_empty() {
        return json!({
            "type": "pr_loop_draft",
            "ok": false,
            "error": PrLoopError::new(
                "missing_workspace",
                "Could not draft commit and PR text: no workspace folder is attached. Recovery: open a chat inside a git repository."
            )
        });
    }
    // The checkout whose pull request is on the screen: the agent's own worktree, if it made one.
    let chat = request.get("session_id").and_then(Value::as_str);
    let shown = crate::working_folder::acted_on(db, chat.unwrap_or_default()).await;
    let ws = shown.as_deref().unwrap_or(Path::new(workspace));
    let branch = current_git_branch(ws)
        .await
        .unwrap_or_else(|_| "HEAD".to_string());
    let base = request
        .get("base")
        .and_then(Value::as_str)
        .unwrap_or("main");
    let (files, spec) = collect_diff_stats(ws, base).await;
    let commits = collect_recent_commit_subjects(ws).await;
    let template = draft_commit_and_pr(&branch, &files, &commits);
    // The chat's agent writes the text when it can; otherwise the template, labelled as one.
    let diff = match spec {
        Some(spec) => worktree_session::run(
            "git",
            ws,
            &["diff", "--no-color", "--no-ext-diff", "-U2", &spec],
        )
        .await
        .ok()
        .filter(|out| out.ok)
        .map(|out| out.stdout)
        .unwrap_or_default(),
        None => String::new(),
    };
    let session = request.get("session_id").and_then(Value::as_str);
    let context = crate::commit_writer::PrContext {
        branch: &branch,
        base,
        files: &files,
        recent: &commits,
        diff: &diff,
    };
    let (proposal, written) = crate::commit_writer::pr_draft(db, session, context, template).await;
    json!({
        "type": "pr_loop_draft",
        "ok": true,
        "branch": branch,
        "draft": proposal,
        "written": written,
    })
}

async fn handle_create_stacked(forge: &dyn ForgeProvider, request: &Value) -> Value {
    let workspace = request
        .get("workspace")
        .and_then(Value::as_str)
        .unwrap_or("");
    let title = request
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let body = request
        .get("body")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let base_branch = request
        .get("base_branch")
        .and_then(Value::as_str)
        .unwrap_or("main")
        .trim()
        .to_string();
    let draft = request
        .get("draft")
        .and_then(Value::as_bool)
        .unwrap_or(false);

    if title.is_empty() {
        return json!({
            "type": "pr_loop_create_stacked",
            "ok": false,
            "error": PrLoopError::new(
                "missing_title",
                "Could not create PR: title is empty. Why: a pull request requires a title. Recovery: enter a PR title or click Draft from diff."
            )
        });
    }
    let ws = Path::new(workspace);
    let head_branch = match current_git_branch(ws).await {
        Ok(b) => b,
        Err(err) => {
            return json!({
                "type": "pr_loop_create_stacked",
                "ok": false,
                "error": err,
            });
        }
    };
    let req = CreatePrRequest {
        title,
        body,
        base_branch,
        draft,
    };
    match forge.create_pr(ws, &head_branch, &req).await {
        Ok(created) => json!({
            "type": "pr_loop_create_stacked",
            "ok": true,
            "pr": created,
        }),
        Err(err) => json!({
            "type": "pr_loop_create_stacked",
            "ok": false,
            "error": err,
        }),
    }
}

async fn handle_watch_config(db: &Arc<Mutex<Database>>, request: &Value) -> Value {
    let session_id = request
        .get("session_id")
        .and_then(Value::as_str)
        .unwrap_or("");
    if session_id.is_empty() {
        return json!({
            "type": "pr_loop_watch_config",
            "ok": false,
            "error": PrLoopError::new(
                "missing_session",
                "Could not update PR watch setting: no session ID provided. Recovery: select an active chat and try again."
            )
        });
    }
    let watch_enabled = request
        .get("watch_enabled")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let auto_fix = request
        .get("auto_fix")
        .and_then(Value::as_bool)
        .unwrap_or(false);

    let guard = db.lock().await;
    let mut all = load_watch_configs(&guard);
    let entry = all.entry(session_id.to_string()).or_default();
    entry.watch_enabled = watch_enabled;
    entry.auto_fix = auto_fix;
    let saved = entry.clone();
    match save_watch_configs(&guard, &all) {
        Ok(()) => json!({
            "type": "pr_loop_watch_config",
            "ok": true,
            "watch": saved,
        }),
        Err(err) => json!({
            "type": "pr_loop_watch_config",
            "ok": false,
            "error": err,
        }),
    }
}

fn handle_build_fix_prompt(request: &Value) -> Value {
    let branch = request
        .get("branch")
        .and_then(Value::as_str)
        .unwrap_or("HEAD");
    let pr_number = request.get("pr_number").and_then(Value::as_u64);
    let mode = request
        .get("mode")
        .and_then(Value::as_str)
        .unwrap_or("all_failing_checks");
    if mode == "review_comment" {
        if let Some(comment) = request
            .get("comment")
            .cloned()
            .and_then(|v| serde_json::from_value::<PrReviewComment>(v).ok())
        {
            let prompt = build_fix_prompt(branch, pr_number, &FixTarget::ReviewComment(comment));
            return json!({
                "type": "pr_loop_build_fix_prompt",
                "ok": true,
                "prompt": prompt,
            });
        }
        return json!({
            "type": "pr_loop_build_fix_prompt",
            "ok": false,
            "error": PrLoopError::new(
                "missing_comment",
                "Could not build fix prompt: review comment payload is missing. Recovery: select a review comment and try again."
            )
        });
    }

    let checks: Vec<PrCheck> = request
        .get("checks")
        .cloned()
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default();
    let trimmed_logs: HashMap<String, String> = request
        .get("trimmed_logs")
        .cloned()
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default();
    let prompt = build_fix_prompt(
        branch,
        pr_number,
        &FixTarget::AllFailingChecks {
            checks,
            trimmed_logs,
        },
    );
    json!({
        "type": "pr_loop_build_fix_prompt",
        "ok": true,
        "prompt": prompt,
    })
}

async fn current_git_branch(workspace: &Path) -> Result<String, PrLoopError> {
    let out = worktree_session::run("git", workspace, &["rev-parse", "--abbrev-ref", "HEAD"])
        .await
        .map_err(|err| {
            PrLoopError::new(
                "git_unavailable",
                format!(
                    "Could not detect git branch: {err}. Why: git failed to run in this workspace. Recovery: verify this folder is a git repository."
                ),
            )
        })?;
    if !out.ok {
        return Err(PrLoopError::new(
            "not_a_git_repo",
            "Could not detect git branch. Why: this folder is not a git repository or has no commits yet. Recovery: initialize git or switch to a git workspace.",
        ));
    }
    Ok(out.stdout.trim().to_string())
}

/// Merge `git diff --numstat` and `--name-status` output into file stats.
pub fn parse_diff_stats(numstat: &str, name_status: &str) -> Vec<DiffFileStat> {
    let mut statuses: HashMap<String, String> = HashMap::new();
    for line in name_status.lines() {
        let mut parts = line.split('\t');
        let Some(code) = parts.next() else { continue };
        let Some(letter) = code.chars().next() else {
            continue;
        };
        if let Some(path) = parts.next_back() {
            statuses.insert(path.to_string(), letter.to_string());
        }
    }
    numstat
        .lines()
        .filter_map(|line| {
            let mut parts = line.split('\t');
            let added = parts.next()?.parse::<u32>().unwrap_or(0);
            let deleted = parts.next()?.parse::<u32>().unwrap_or(0);
            let path = parts.next_back()?.to_string();
            let status = statuses
                .get(&path)
                .cloned()
                .unwrap_or_else(|| "M".to_string());
            Some(DiffFileStat {
                path,
                added,
                deleted,
                status,
            })
        })
        .collect()
}

/// Diff the branch against its merge-base with `base` so committed work is
/// included (the normal case when opening a PR). Falls back to uncommitted
/// changes when the base cannot be resolved.
async fn collect_diff_stats(workspace: &Path, base: &str) -> (Vec<DiffFileStat>, Option<String>) {
    let mut specs: Vec<String> = Vec::new();
    if !base.is_empty() && !base.starts_with('-') {
        specs.push(format!("origin/{base}...HEAD"));
        specs.push(format!("{base}...HEAD"));
    }
    specs.push("HEAD".to_string());
    for spec in specs {
        let num = worktree_session::run("git", workspace, &["diff", "--numstat", &spec]).await;
        let Ok(num) = num else { continue };
        if !num.ok {
            continue;
        }
        let ns = worktree_session::run("git", workspace, &["diff", "--name-status", &spec])
            .await
            .ok()
            .filter(|o| o.ok)
            .map(|o| o.stdout)
            .unwrap_or_default();
        return (parse_diff_stats(&num.stdout, &ns), Some(spec));
    }
    (Vec::new(), None)
}

async fn collect_recent_commit_subjects(workspace: &Path) -> Vec<String> {
    let out =
        match worktree_session::run("git", workspace, &["log", "-n", "5", "--pretty=format:%s"])
            .await
        {
            Ok(o) if o.ok => o,
            _ => return Vec::new(),
        };
    out.stdout
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

fn load_all_worktree_records() -> Vec<WorktreeRecord> {
    let root = worktree_session::managed_root();
    worktree_session::record_index(&root)
        .into_values()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    struct MockForge {
        details: Result<PrDetails, PrLoopError>,
        log: Result<String, PrLoopError>,
        created: Result<CreatedPr, PrLoopError>,
    }

    impl ForgeProvider for MockForge {
        fn kind(&self) -> ForgeKind {
            ForgeKind::Github
        }
        fn pr_details<'a>(
            &'a self,
            _workspace: &'a Path,
            _branch: &'a str,
        ) -> ForgeFuture<'a, PrDetails> {
            let res = self.details.clone();
            Box::pin(async move { res })
        }
        fn failing_check_log<'a>(
            &'a self,
            _workspace: &'a Path,
            _check: &'a PrCheck,
        ) -> ForgeFuture<'a, String> {
            let res = self.log.clone();
            Box::pin(async move { res })
        }
        fn create_pr<'a>(
            &'a self,
            _workspace: &'a Path,
            _head_branch: &'a str,
            _req: &'a CreatePrRequest,
        ) -> ForgeFuture<'a, CreatedPr> {
            let res = self.created.clone();
            Box::pin(async move { res })
        }
    }

    #[test]
    fn parses_github_pr_json_with_checks_durations_and_reviews() {
        let sample = br#"{
            "number": 512,
            "url": "https://github.com/org/repo/pull/512",
            "state": "OPEN",
            "title": "feat(daemon): add PR loop",
            "body": "Summary body",
            "headRefName": "feat/pr-loop",
            "baseRefName": "main",
            "mergeable": "MERGEABLE",
            "statusCheckRollup": [
                {
                    "name": "cargo test",
                    "status": "COMPLETED",
                    "conclusion": "FAILURE",
                    "startedAt": "2026-12-03T01:00:00Z",
                    "completedAt": "2026-12-03T01:02:15Z",
                    "detailsUrl": "https://github.com/org/repo/actions/runs/987654/job/1"
                },
                {
                    "name": "web lint",
                    "status": "IN_PROGRESS",
                    "conclusion": null
                }
            ],
            "reviews": [
                {
                    "id": "rev-1",
                    "author": { "login": "alice" },
                    "state": "CHANGES_REQUESTED",
                    "body": "Please trim ANSI codes from failure logs.",
                    "submittedAt": "2026-12-03T01:05:00Z"
                }
            ]
        }"#;
        let pr = parse_github_pr_json(sample, "feat/pr-loop").expect("valid pr json");
        assert_eq!(pr.number, 512);
        assert_eq!(pr.mergeable, "MERGEABLE");
        assert_eq!(pr.checks.len(), 2);
        assert_eq!(pr.checks[0].state, CheckState::Failed);
        assert_eq!(pr.checks[0].duration_secs, Some(135));
        assert_eq!(pr.checks[0].run_id.as_deref(), Some("987654"));
        assert_eq!(pr.checks[1].state, CheckState::Running);
        assert_eq!(pr.reviews.len(), 1);
        assert_eq!(pr.reviews[0].author, "alice");
        assert_eq!(pr.reviews[0].state, "CHANGES_REQUESTED");
    }

    #[test]
    fn pr_list_parses_and_records_filter_by_repo() {
        let m =
            parse_pr_list_json(r#"[{"headRefName":"a","state":"MERGED","number":3,"url":"u"}]"#);
        assert_eq!(
            m.get("a"),
            Some(&(3, "MERGED".to_string(), "u".to_string()))
        );
        let rec = |repo: &str, path: &str| WorktreeRecord {
            session_id: "s".into(),
            repo: repo.into(),
            path: path.into(),
            cwd: path.into(),
            branch: "b".into(),
            base_branch: "main".into(),
            base_commit: "c".into(),
            created_at: "t".into(),
            owner_kind: None,
            archived: false,
        };
        let kept = records_for_repo(
            vec![rec("C:\\r1", "C:\\w1"), rec("C:\\r2", "C:\\w2")],
            "C:/w1",
            "C:/w1",
        );
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].repo, "C:\\r1");
    }

    #[test]
    fn rejects_non_numeric_run_ids_and_missing_pr_numbers() {
        assert!(is_valid_run_id("987654"));
        assert!(!is_valid_run_id("--repo=x"));
        assert!(!is_valid_run_id(""));
        assert_eq!(
            pr_number_from_url("https://github.com/o/r/pull/42\n"),
            Some(42)
        );
        assert_eq!(pr_number_from_url("created ok"), None);
    }

    #[test]
    fn diff_stats_carry_real_status_letters() {
        let files = parse_diff_stats(
            "3\t1\ta.rs\n0\t9\tb.rs\n2\t0\tnew.rs\n",
            "M\ta.rs\nD\tb.rs\nA\tnew.rs\n",
        );
        assert_eq!(files.len(), 3);
        assert_eq!(files[1].status, "D");
        assert_eq!(files[2].status, "A");
    }

    #[test]
    fn trims_failure_log_and_strips_ansi() {
        let raw = "step 1 ok\nstep 2 ok\n\x1b[31merror[E0425]: cannot find value `x`\x1b[0m\n  --> src/lib.rs:10:5\ntest result: FAILED. 1 passed; 1 failed\n";
        let trimmed = trim_failure_log(raw, 20, 2000);
        assert!(!trimmed.contains("\x1b["));
        assert!(trimmed.contains("error[E0425]"));
        assert!(trimmed.contains("test result: FAILED"));
    }

    #[test]
    fn builds_fix_prompts_without_ai_attribution() {
        let comment = PrReviewComment {
            id: "c1".into(),
            author: "bob".into(),
            state: "CHANGES_REQUESTED".into(),
            body: "Handle empty workspace path.".into(),
            path: Some("crates/daemon/src/pr_loop.rs".into()),
            line: Some(42),
            submitted_at: None,
        };
        let prompt = build_fix_prompt(
            "feat/pr-loop",
            Some(512),
            &FixTarget::ReviewComment(comment),
        );
        assert!(prompt.contains("@bob"));
        assert!(prompt.contains("crates/daemon/src/pr_loop.rs:42"));
        assert!(!prompt.to_ascii_lowercase().contains("generated by"));
    }

    #[test]
    fn drafts_plain_commit_and_pr_from_diff() {
        let files = vec![
            DiffFileStat {
                path: "crates/daemon/src/pr_loop.rs".into(),
                added: 120,
                deleted: 10,
                status: "A".into(),
            },
            DiffFileStat {
                path: "crates/daemon/src/remote.rs".into(),
                added: 8,
                deleted: 1,
                status: "M".into(),
            },
        ];
        let draft = draft_commit_and_pr("feat/pr-loop", &files, &[]);
        assert_eq!(draft.commit_message, "feat(daemon): pr loop");
        assert_eq!(draft.pr_title, "feat(daemon): pr loop");
        assert!(draft.pr_body.contains("2 file(s) changed (+128 / -11)"));
        assert!(!draft.pr_body.to_ascii_lowercase().contains("ai"));
    }

    #[test]
    fn computes_pr_stack_order_and_rebase_hint_when_parent_merged() {
        let nodes = vec![
            StackNodeInput {
                branch: "feat/child".into(),
                base_branch: "feat/parent".into(),
                pr_number: Some(102),
                pr_state: Some("OPEN".into()),
                pr_url: None,
            },
            StackNodeInput {
                branch: "feat/parent".into(),
                base_branch: "main".into(),
                pr_number: Some(101),
                pr_state: Some("MERGED".into()),
                pr_url: None,
            },
        ];
        let stack = compute_pr_stack("feat/child", &nodes);
        assert_eq!(stack.len(), 2);
        assert_eq!(stack[0].branch, "feat/parent");
        assert_eq!(stack[1].branch, "feat/child");
        assert!(stack[1].is_current);
        assert!(stack[1].parent_merged);
        assert!(
            stack[1]
                .rebase_hint
                .as_deref()
                .unwrap_or("")
                .contains("Rebase 'feat/child' onto 'main'")
        );
    }

    #[test]
    fn watch_never_auto_fixes_unless_opted_in() {
        let checks = vec![PrCheck {
            name: "cargo test".into(),
            state: CheckState::Failed,
            conclusion: Some("FAILURE".into()),
            duration_secs: Some(30),
            details_url: None,
            run_id: None,
        }];
        let offer_cfg = PrWatchConfig {
            watch_enabled: true,
            auto_fix: false,
            last_ci_state: Some("running".into()),
        };
        let ev = evaluate_ci_transition("feat/pr-loop", Some(512), &checks, &offer_cfg);
        assert!(matches!(ev, CiWatchEvent::OfferFix { .. }));

        let auto_cfg = PrWatchConfig {
            watch_enabled: true,
            auto_fix: true,
            last_ci_state: Some("running".into()),
        };
        let ev_auto = evaluate_ci_transition("feat/pr-loop", Some(512), &checks, &auto_cfg);
        assert!(matches!(ev_auto, CiWatchEvent::AutoFix { .. }));
    }

    #[tokio::test]
    async fn mock_forge_check_log_and_create_stacked_pr() {
        let forge = MockForge {
            details: Err(PrLoopError::new("pr_not_found", "none")),
            log: Ok("ok\nERROR: test failed\n".into()),
            created: Ok(CreatedPr {
                forge: ForgeKind::Github,
                number: Some(77),
                url: "https://github.com/org/repo/pull/77".into(),
                base_branch: "feat/parent".into(),
                head_branch: "feat/child".into(),
            }),
        };
        let check = PrCheck {
            name: "unit".into(),
            state: CheckState::Failed,
            conclusion: Some("FAILURE".into()),
            duration_secs: None,
            details_url: None,
            run_id: Some("123".into()),
        };
        let log = forge
            .failing_check_log(Path::new("."), &check)
            .await
            .expect("mock log");
        assert!(trim_failure_log(&log, 10, 500).contains("ERROR: test failed"));

        let created = forge
            .create_pr(
                Path::new("."),
                "feat/child",
                &CreatePrRequest {
                    title: "feat: child".into(),
                    body: "Stacked on parent".into(),
                    base_branch: "feat/parent".into(),
                    draft: false,
                },
            )
            .await
            .expect("mock created");
        assert_eq!(created.base_branch, "feat/parent");
        assert_eq!(created.number, Some(77));
    }
}
