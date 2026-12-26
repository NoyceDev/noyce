//! Pull request review: the full view of one pull request (timeline, inline review threads
//! with file, line and diff hunk, checks), its diff, replies, resolving threads and review
//! actions (approve, request changes, comment, ready for review, draft, close, reopen).
//!
//! GitHub goes through its GraphQL and REST APIs with the GitHub CLI's sign-in
//! (`gh auth token`), GitLab through REST v4 (plus GraphQL for Request changes) with the token
//! from Settings > GitLab, and Bitbucket Cloud through REST 2.0 with the credentials from
//! Settings > Bitbucket. Merging stays with the existing `git_merge_pr` command.

use crate::forge::ForgeAuth as _;
use crate::forge::{self, BitbucketConfig, ForgeKind, GitLabConfig};
use crate::pr_loop::{CheckState, PrCheck, normalize_check_state, parse_duration_secs};
use crate::worktree_session;
use noyce_store::Database;
use serde::Serialize;
use serde_json::{Value, json};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Mutex;

/// Diff hunk lines kept before the commented line (plus the `@@` header).
const MAX_HUNK_LINES: usize = 24;
/// Longest comment or description body kept, in characters.
const MAX_BODY_CHARS: usize = 20_000;
/// Longest body Noyce sends to a forge.
const MAX_SEND_CHARS: usize = 60_000;
/// Largest pull request diff returned to the app, in bytes.
const MAX_DIFF_BYTES: usize = 6 * 1024 * 1024;
/// Pages of review threads or comments read before stopping.
const MAX_PAGES: usize = 5;
const MAX_LOG_LINES: usize = 80;
const MAX_LOG_CHARS: usize = 6000;

/// One comment in a review thread or on the pull request timeline.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct ThreadComment {
    pub(crate) id: String,
    pub(crate) author: String,
    pub(crate) body: String,
    pub(crate) created_at: Option<String>,
    pub(crate) url: Option<String>,
}

/// An inline review thread anchored to a file and line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct ReviewThread {
    /// GitHub thread node id, GitLab discussion id, or Bitbucket root comment id.
    pub(crate) id: String,
    pub(crate) path: Option<String>,
    /// Line in the current diff, or `None` when the thread is outdated.
    pub(crate) line: Option<u32>,
    /// Line when the comment was written.
    pub(crate) original_line: Option<u32>,
    /// First line of a multi-line comment.
    pub(crate) start_line: Option<u32>,
    /// `new` for the changed file, `old` for the removed side.
    pub(crate) side: String,
    pub(crate) diff_hunk: String,
    pub(crate) is_resolved: bool,
    pub(crate) is_outdated: bool,
    pub(crate) can_reply: bool,
    pub(crate) can_resolve: bool,
    /// Why the thread cannot be resolved or reopened, when it cannot.
    pub(crate) resolve_note: Option<String>,
    pub(crate) comments: Vec<ThreadComment>,
}

/// A submitted review (approval, change request or review comment).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct TimelineReview {
    pub(crate) id: String,
    pub(crate) author: String,
    /// `APPROVED`, `CHANGES_REQUESTED`, `COMMENTED` or `DISMISSED`.
    pub(crate) state: String,
    pub(crate) body: String,
    pub(crate) submitted_at: Option<String>,
    pub(crate) url: Option<String>,
}

/// Whether an action can be offered, and why not when it cannot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Availability {
    pub(crate) available: bool,
    pub(crate) reason: Option<String>,
}

impl Availability {
    fn yes() -> Self {
        Self {
            available: true,
            reason: None,
        }
    }
    fn no(reason: impl Into<String>) -> Self {
        Self {
            available: false,
            reason: Some(reason.into()),
        }
    }
    fn when(ok: bool, reason: impl Into<String>) -> Self {
        if ok { Self::yes() } else { Self::no(reason) }
    }
}

/// The review actions this forge and this pull request allow.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Capabilities {
    pub(crate) approve: Availability,
    pub(crate) request_changes: Availability,
    pub(crate) comment: Availability,
    pub(crate) ready: Availability,
    pub(crate) draft: Availability,
    pub(crate) merge: Availability,
    pub(crate) close: Availability,
    pub(crate) reopen: Availability,
    pub(crate) failing_logs: Availability,
}

/// Everything the pull request tab shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct PrView {
    pub(crate) forge: &'static str,
    pub(crate) number: u64,
    pub(crate) title: String,
    pub(crate) body: String,
    pub(crate) url: String,
    /// `OPEN`, `MERGED` or `CLOSED`.
    pub(crate) state: String,
    pub(crate) is_draft: bool,
    pub(crate) author: String,
    pub(crate) head_branch: String,
    pub(crate) base_branch: String,
    /// `MERGEABLE`, `CONFLICTING` or `UNKNOWN`.
    pub(crate) mergeable: String,
    pub(crate) review_decision: Option<String>,
    pub(crate) checks: Vec<PrCheck>,
    pub(crate) reviews: Vec<TimelineReview>,
    pub(crate) comments: Vec<ThreadComment>,
    pub(crate) threads: Vec<ReviewThread>,
    pub(crate) capabilities: Capabilities,
    /// Plain notes about what is not shown (for example only the latest 100 comments).
    pub(crate) notes: Vec<String>,
    pub(crate) viewer: Option<String>,
}

/// GitHub (github.com or GitHub Enterprise) API access.
#[derive(Clone)]
pub(crate) struct GithubCtx {
    pub(crate) graphql: String,
    pub(crate) rest: String,
    pub(crate) owner: String,
    pub(crate) repo: String,
    pub(crate) token: String,
}

/// GitLab REST v4 access.
#[derive(Clone)]
pub(crate) struct GitlabCtx {
    pub(crate) api_base: String,
    pub(crate) project: String,
    pub(crate) token: String,
}

/// Bitbucket Cloud REST 2.0 access.
#[derive(Clone)]
pub(crate) struct BitbucketCtx {
    pub(crate) api_base: String,
    pub(crate) project: String,
    pub(crate) user: String,
    pub(crate) token: String,
}

/// The forge behind a workspace's `origin`, with credentials.
#[derive(Clone)]
pub(crate) enum ForgeCtx {
    Github(GithubCtx),
    Gitlab(GitlabCtx),
    Bitbucket(BitbucketCtx),
}

/// Which forge a remote points at, before credentials are read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ForgePlan {
    Github {
        host: String,
        owner: String,
        repo: String,
    },
    Gitlab(String, String),
    Bitbucket(String, String),
}

/// A review action on the whole pull request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PrAction {
    Approve,
    RequestChanges,
    Comment,
    Ready,
    Draft,
    Close,
    Reopen,
}

impl PrAction {
    fn parse(raw: &str) -> Option<Self> {
        Some(match raw {
            "approve" => Self::Approve,
            "request_changes" => Self::RequestChanges,
            "comment" => Self::Comment,
            "ready" => Self::Ready,
            "draft" => Self::Draft,
            "close" => Self::Close,
            "reopen" => Self::Reopen,
            _ => return None,
        })
    }
    fn needs_body(self) -> bool {
        matches!(self, Self::Comment | Self::RequestChanges)
    }
}

type R<T> = Result<T, String>;

fn client() -> R<reqwest::Client> {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(25))
        .user_agent("Noyce")
        .build()
        .map_err(|e| format!("Could not start a network client: {e}. Restart Noyce and try again."))
}

fn str_at(v: &Value, ptr: &str) -> String {
    v.pointer(ptr)
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned()
}

fn opt_str(v: &Value, ptr: &str) -> Option<String> {
    v.pointer(ptr)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

fn u32_at(v: &Value, ptr: &str) -> Option<u32> {
    v.pointer(ptr)
        .and_then(Value::as_u64)
        .and_then(|n| u32::try_from(n).ok())
        .filter(|n| *n > 0)
}

fn id_at(v: &Value, ptr: &str) -> String {
    match v.pointer(ptr) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

fn bounded(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let mut out: String = text.chars().take(max).collect();
    out.push_str("\n[cut: the rest is on the forge]");
    out
}

/// Keeps a diff hunk's `@@` header and the last [`MAX_HUNK_LINES`] lines (the ones nearest
/// the commented line).
pub(crate) fn trim_hunk(hunk: &str) -> String {
    let lines: Vec<&str> = hunk.lines().collect();
    if lines.len() <= MAX_HUNK_LINES + 1 {
        return lines.join("\n");
    }
    let header = lines.first().filter(|l| l.starts_with("@@"));
    let tail = &lines[lines.len() - MAX_HUNK_LINES..];
    let mut out: Vec<&str> = Vec::with_capacity(MAX_HUNK_LINES + 1);
    if let Some(h) = header {
        out.push(h);
    }
    out.extend_from_slice(tail);
    out.join("\n")
}

fn parse_hunk_header(line: &str) -> Option<(u32, u32)> {
    let rest = line.strip_prefix("@@ -")?;
    let (old, rest) = rest.split_once(" +")?;
    let new = rest.split(' ').next()?;
    let start = |s: &str| s.split(',').next().and_then(|n| n.parse::<u32>().ok());
    Some((start(old)?, start(new)?))
}

fn diff_file_matches(header: &str, path: &str) -> bool {
    header.ends_with(&format!(" b/{path}")) || header.starts_with(&format!("a/{path} "))
}

/// The diff hunk of `path` up to and including `line` (new side, or old side when
/// `old_side`), trimmed like GitHub's `diffHunk`. Empty when the line is not in the diff.
pub(crate) fn hunk_for_line(diff: &str, path: &str, line: u32, old_side: bool) -> String {
    let mut in_file = false;
    let mut hunk: Vec<&str> = Vec::new();
    let (mut old_no, mut new_no) = (0u32, 0u32);
    for raw in diff.lines() {
        if let Some(rest) = raw.strip_prefix("diff --git ") {
            in_file = diff_file_matches(rest, path);
            hunk.clear();
            continue;
        }
        if !in_file {
            continue;
        }
        if raw.starts_with("@@") {
            hunk.clear();
            if let Some((o, n)) = parse_hunk_header(raw) {
                old_no = o;
                new_no = n;
                hunk.push(raw);
            }
            continue;
        }
        if hunk.is_empty() {
            continue;
        }
        let (is_old, is_new) = match raw.as_bytes().first() {
            Some(b'+') => (false, true),
            Some(b'-') => (true, false),
            Some(b'\\') => {
                hunk.push(raw);
                continue;
            }
            _ => (true, true),
        };
        hunk.push(raw);
        let hit = if old_side {
            is_old && old_no == line
        } else {
            is_new && new_no == line
        };
        if hit {
            return trim_hunk(&hunk.join("\n"));
        }
        if is_old {
            old_no += 1;
        }
        if is_new {
            new_no += 1;
        }
    }
    String::new()
}

/// Works out the forge for a remote URL, using the saved GitLab host to recognise
/// self-hosted GitLab. Unknown hosts are treated as GitHub Enterprise.
pub(crate) fn plan_forge(remote_url: &str, gitlab_host: Option<&str>) -> R<ForgePlan> {
    if let Some(err) = forge::gitlab_host_mismatch(remote_url, gitlab_host) {
        return Err(err.to_string());
    }
    let detected = forge::detect_forge(remote_url, gitlab_host);
    if detected.host.is_empty() || detected.project_path.is_empty() {
        let shown = noyce_core::origin::remote_without_login(remote_url);
        return Err(format!(
            "Could not read the origin remote ({shown}). Noyce reads pull requests from GitHub, GitLab and Bitbucket Cloud remotes. Set origin to the repository's https or ssh address, then try again."
        ));
    }
    match detected.kind {
        ForgeKind::Gitlab => Ok(ForgePlan::Gitlab(detected.api_base, detected.project_path)),
        ForgeKind::Bitbucket => Ok(ForgePlan::Bitbucket(
            detected.api_base,
            detected.project_path,
        )),
        ForgeKind::Github | ForgeKind::Unknown => {
            let mut parts = detected.project_path.split('/');
            let (Some(owner), Some(repo), None) = (parts.next(), parts.next(), parts.next()) else {
                return Err(format!(
                    "The origin remote points at {} on {}, which is not an owner/repository path. Noyce reads GitHub pull requests by owner and repository. Check the origin remote, then try again.",
                    detected.project_path, detected.host
                ));
            };
            Ok(ForgePlan::Github {
                host: detected.host,
                owner: owner.to_owned(),
                repo: repo.to_owned(),
            })
        }
    }
}

/// GitHub API addresses for a host: github.com, or GitHub Enterprise Server.
pub(crate) fn github_endpoints(host: &str) -> (String, String) {
    if host.eq_ignore_ascii_case("github.com") {
        (
            "https://api.github.com/graphql".to_owned(),
            "https://api.github.com".to_owned(),
        )
    } else {
        (
            format!("https://{host}/api/graphql"),
            format!("https://{host}/api/v3"),
        )
    }
}

async fn github_token(workspace: &Path, host: &str) -> R<String> {
    let out = worktree_session::run("gh", workspace, &["auth", "token", "--hostname", host])
        .await
        .map_err(|_| {
            "Could not run the GitHub CLI (gh). Noyce reads GitHub pull requests with your gh sign-in. Install gh from cli.github.com, run gh auth login in a terminal, then try again.".to_owned()
        })?;
    let token = out.stdout.trim().to_owned();
    if !out.ok || token.is_empty() {
        return Err(if host.eq_ignore_ascii_case("github.com") {
            "The GitHub CLI is not signed in. Noyce uses your gh sign-in to read and review pull requests. Run gh auth login in a terminal, then try again.".to_owned()
        } else {
            format!(
                "The GitHub CLI is not signed in to {host}. This repository's origin is on {host}, which Noyce treats as GitHub Enterprise. If it is GitHub Enterprise, run gh auth login --hostname {host}. If it is a GitLab server, save it in Settings > GitLab. Then try again."
            )
        });
    }
    Ok(token)
}

/// Builds the forge context for a workspace scoped strictly to `profile_id` (fail closed).
pub(crate) async fn forge_for_workspace_in_profile(
    workspace: &Path,
    profile_id: &str,
    profile_name: &str,
) -> R<ForgeCtx> {
    let remote = worktree_session::run("git", workspace, &["remote", "get-url", "origin"])
        .await
        .ok()
        .filter(|o| o.ok)
        .map(|o| o.stdout.trim().to_owned())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            "This project has no origin remote, so it has no pull requests to show. Add the repository as origin (git remote add origin <url>), push your branch, then try again.".to_owned()
        })?;
    let gitlab: Option<GitLabConfig> = forge::load_gitlab_config_for_profile(profile_id);
    let plan = plan_forge(&remote, gitlab.as_ref().map(|c| c.host.as_str()))?;
    match plan {
        ForgePlan::Github { host, owner, repo } => {
            let token = github_token(workspace, &host).await?;
            let (graphql, rest) = github_endpoints(&host);
            Ok(ForgeCtx::Github(GithubCtx {
                graphql,
                rest,
                owner,
                repo,
                token,
            }))
        }
        ForgePlan::Gitlab(api_base, project) => {
            let cfg = gitlab.ok_or_else(|| {
                forge::missing_gitlab_error(
                    forge::host_from_api_base(&api_base),
                    profile_id,
                    profile_name,
                )
                .to_string()
            })?;
            Ok(ForgeCtx::Gitlab(GitlabCtx {
                api_base,
                project,
                token: cfg.token,
            }))
        }
        ForgePlan::Bitbucket(api_base, project) => {
            let cfg: BitbucketConfig = forge::load_bitbucket_config_for_profile(profile_id)
                .ok_or_else(|| {
                    forge::missing_bitbucket_error(profile_id, profile_name).to_string()
                })?;
            Ok(ForgeCtx::Bitbucket(BitbucketCtx {
                api_base,
                project,
                user: cfg.username,
                token: cfg.token,
            }))
        }
    }
}

// ---------------------------------------------------------------------------------------------
// GitHub
// ---------------------------------------------------------------------------------------------

const GH_THREAD_FIELDS: &str = "pageInfo { hasNextPage endCursor } nodes { id path line originalLine startLine originalStartLine diffSide isResolved isOutdated viewerCanResolve viewerCanUnresolve viewerCanReply comments(first: 50) { totalCount nodes { id author { login } body createdAt url diffHunk } } }";

/// The pull request view: details, checks, reviews, timeline comments and the first page of
/// inline review threads.
pub(crate) fn github_view_query() -> String {
    format!(
        "query($owner: String!, $name: String!, $number: Int!) {{ viewer {{ login }} repository(owner: $owner, name: $name) {{ pullRequest(number: $number) {{ id number title body url state isDraft mergeable reviewDecision headRefName baseRefName author {{ login }} viewerCanUpdate viewerDidAuthor commits(last: 1) {{ nodes {{ commit {{ statusCheckRollup {{ contexts(first: 100) {{ nodes {{ __typename ... on CheckRun {{ name status conclusion detailsUrl startedAt completedAt databaseId }} ... on StatusContext {{ context state targetUrl }} }} }} }} }} }} }} reviews(last: 100) {{ totalCount nodes {{ id author {{ login }} state body submittedAt url }} }} comments(last: 100) {{ totalCount nodes {{ id author {{ login }} body createdAt url }} }} reviewThreads(first: 100) {{ {GH_THREAD_FIELDS} }} }} }} }}"
    )
}

/// Later pages of review threads.
pub(crate) fn github_threads_query() -> String {
    format!(
        "query($owner: String!, $name: String!, $number: Int!, $after: String) {{ repository(owner: $owner, name: $name) {{ pullRequest(number: $number) {{ reviewThreads(first: 100, after: $after) {{ {GH_THREAD_FIELDS} }} }} }} }}"
    )
}

const GH_PR_ID_QUERY: &str = "query($owner: String!, $name: String!, $number: Int!) { repository(owner: $owner, name: $name) { pullRequest(number: $number) { id } } }";
pub(crate) const GH_REPLY_MUTATION: &str = "mutation($thread: ID!, $body: String!) { addPullRequestReviewThreadReply(input: {pullRequestReviewThreadId: $thread, body: $body}) { comment { id url } } }";
pub(crate) const GH_RESOLVE_MUTATION: &str = "mutation($thread: ID!) { resolveReviewThread(input: {threadId: $thread}) { thread { id isResolved } } }";
pub(crate) const GH_UNRESOLVE_MUTATION: &str = "mutation($thread: ID!) { unresolveReviewThread(input: {threadId: $thread}) { thread { id isResolved } } }";
const GH_COMMENT_MUTATION: &str = "mutation($subject: ID!, $body: String!) { addComment(input: {subjectId: $subject, body: $body}) { commentEdge { node { id url } } } }";
const GH_REVIEW_MUTATION: &str = "mutation($pr: ID!, $event: PullRequestReviewEvent!, $body: String) { addPullRequestReview(input: {pullRequestId: $pr, event: $event, body: $body}) { pullRequestReview { id state } } }";
const GH_READY_MUTATION: &str = "mutation($pr: ID!) { markPullRequestReadyForReview(input: {pullRequestId: $pr}) { pullRequest { id isDraft } } }";
const GH_DRAFT_MUTATION: &str = "mutation($pr: ID!) { convertPullRequestToDraft(input: {pullRequestId: $pr}) { pullRequest { id isDraft } } }";
const GH_CLOSE_MUTATION: &str = "mutation($pr: ID!) { closePullRequest(input: {pullRequestId: $pr}) { pullRequest { id state } } }";
const GH_REOPEN_MUTATION: &str = "mutation($pr: ID!) { reopenPullRequest(input: {pullRequestId: $pr}) { pullRequest { id state } } }";

fn github_status_error(status: u16, body: &str) -> String {
    let lower = body.to_ascii_lowercase();
    match status {
        401 => "GitHub rejected the GitHub CLI sign-in (HTTP 401). The login is missing or expired. Run gh auth login in a terminal, then try again.".to_owned(),
        403 if lower.contains("rate limit") => "GitHub rate limit reached (HTTP 403). Too many requests were sent in a short window. Wait a few minutes and try again.".to_owned(),
        403 => "GitHub refused the request (HTTP 403). Your gh sign-in may lack the repo scope, or your account cannot do this in the repository. Run gh auth refresh -s repo in a terminal, or ask for access, then try again.".to_owned(),
        404 => "GitHub could not find this repository or pull request (HTTP 404). It may be private and your gh account cannot see it, or the origin remote is wrong. Check gh auth status and the origin remote, then try again.".to_owned(),
        406 => "GitHub will not return this diff because the pull request is too large (HTTP 406). Open the pull request on GitHub to read its files.".to_owned(),
        410 => "GitHub no longer keeps this (HTTP 410). Job logs expire after the repository's log retention period. Re-run the job on GitHub to get a fresh log.".to_owned(),
        _ => format!(
            "GitHub returned an error (HTTP {status}): {}. Check githubstatus.com, then try again.",
            body.lines().next().unwrap_or("no details").chars().take(200).collect::<String>()
        ),
    }
}

/// Turns GraphQL `errors` into one plain message with a way forward.
pub(crate) fn github_graphql_error(errors: &[Value]) -> String {
    let messages: Vec<String> = errors
        .iter()
        .filter_map(|e| e.get("message").and_then(Value::as_str))
        .map(|m| m.chars().take(240).collect())
        .collect();
    let joined = if messages.is_empty() {
        "no details".to_owned()
    } else {
        messages.join("; ")
    };
    let lower = joined.to_ascii_lowercase();
    let recovery = if lower.contains("could not resolve to a pullrequest")
        || lower.contains("could not resolve to a repository")
    {
        "Check that the pull request number is right and that your gh account can see the repository."
    } else if lower.contains("own pull request") {
        "GitHub does not let authors approve or request changes on their own pull request. Ask a teammate to review it."
    } else if lower.contains("not accessible") || lower.contains("permission") {
        "Your gh sign-in cannot do this in the repository. Run gh auth refresh -s repo, or ask for write access."
    } else if lower.contains("rate limit") {
        "Wait a few minutes and try again."
    } else {
        "Refresh the pull request, then try again, or do this on GitHub."
    };
    format!("GitHub did not accept the request: {joined}. {recovery}")
}

/// Sends one GraphQL request to GitHub and returns `data`.
pub(crate) async fn github_graphql(ctx: &GithubCtx, query: &str, variables: Value) -> R<Value> {
    let resp = client()?
        .post(&ctx.graphql)
        .bearer_auth(&ctx.token)
        .json(&json!({ "query": query, "variables": variables }))
        .send()
        .await
        .map_err(|_| {
            "Could not reach GitHub. Your network connection may be down, or a VPN or firewall is blocking api.github.com. Check your connection and try again.".to_owned()
        })?;
    let status = resp.status().as_u16();
    let body = resp.text().await.unwrap_or_default();
    if status != 200 {
        return Err(github_status_error(status, &body));
    }
    let val: Value = serde_json::from_str(&body).map_err(|_| {
        "GitHub answered with something that is not JSON. Try again in a moment.".to_owned()
    })?;
    if let Some(errors) = val.get("errors").and_then(Value::as_array)
        && !errors.is_empty()
    {
        return Err(github_graphql_error(errors));
    }
    Ok(val.get("data").cloned().unwrap_or(Value::Null))
}

fn gh_login(v: &Value, ptr: &str) -> String {
    let login = str_at(v, ptr);
    if login.is_empty() {
        "ghost".to_owned()
    } else {
        login
    }
}

fn job_id_from_url(url: &str) -> Option<String> {
    let (_, rest) = url.split_once("/job/")?;
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    (!digits.is_empty()).then_some(digits)
}

/// Parses `reviewThreads.nodes`.
pub(crate) fn parse_github_threads(nodes: &[Value]) -> Vec<ReviewThread> {
    nodes
        .iter()
        .map(|t| {
            let comments: Vec<ThreadComment> = t
                .pointer("/comments/nodes")
                .and_then(Value::as_array)
                .map(|cs| {
                    cs.iter()
                        .map(|c| ThreadComment {
                            id: str_at(c, "/id"),
                            author: gh_login(c, "/author/login"),
                            body: bounded(&str_at(c, "/body"), MAX_BODY_CHARS),
                            created_at: opt_str(c, "/createdAt"),
                            url: opt_str(c, "/url"),
                        })
                        .collect()
                })
                .unwrap_or_default();
            let hunk = t
                .pointer("/comments/nodes/0/diffHunk")
                .and_then(Value::as_str)
                .map(trim_hunk)
                .unwrap_or_default();
            let is_resolved = t.get("isResolved").and_then(Value::as_bool) == Some(true);
            let can_resolve = if is_resolved {
                t.get("viewerCanUnresolve").and_then(Value::as_bool)
            } else {
                t.get("viewerCanResolve").and_then(Value::as_bool)
            } == Some(true);
            ReviewThread {
                id: str_at(t, "/id"),
                path: opt_str(t, "/path"),
                line: u32_at(t, "/line"),
                original_line: u32_at(t, "/originalLine"),
                start_line: u32_at(t, "/startLine").or_else(|| u32_at(t, "/originalStartLine")),
                side: if str_at(t, "/diffSide") == "LEFT" {
                    "old"
                } else {
                    "new"
                }
                .to_owned(),
                diff_hunk: hunk,
                is_resolved,
                is_outdated: t.get("isOutdated").and_then(Value::as_bool) == Some(true),
                can_reply: t.get("viewerCanReply").and_then(Value::as_bool) != Some(false),
                can_resolve,
                resolve_note: (!can_resolve).then(|| {
                    "GitHub only lets the pull request author and people with write access resolve threads, and your gh account is neither here.".to_owned()
                }),
                comments,
            }
        })
        .collect()
}

fn parse_github_checks(pr: &Value) -> Vec<PrCheck> {
    let Some(nodes) = pr
        .pointer("/commits/nodes/0/commit/statusCheckRollup/contexts/nodes")
        .and_then(Value::as_array)
    else {
        return Vec::new();
    };
    nodes
        .iter()
        .map(|n| {
            if n.get("__typename").and_then(Value::as_str) == Some("StatusContext") {
                let state = str_at(n, "/state");
                PrCheck {
                    name: str_at(n, "/context"),
                    state: normalize_check_state("", Some(&state)),
                    conclusion: Some(state).filter(|s| !s.is_empty()),
                    duration_secs: None,
                    details_url: opt_str(n, "/targetUrl"),
                    run_id: None,
                }
            } else {
                let details_url = opt_str(n, "/detailsUrl");
                let conclusion = opt_str(n, "/conclusion");
                PrCheck {
                    name: str_at(n, "/name"),
                    state: normalize_check_state(&str_at(n, "/status"), conclusion.as_deref()),
                    conclusion,
                    duration_secs: parse_duration_secs(
                        n.get("startedAt").and_then(Value::as_str),
                        n.get("completedAt").and_then(Value::as_str),
                    ),
                    run_id: details_url.as_deref().and_then(job_id_from_url),
                    details_url,
                }
            }
        })
        .collect()
}

fn github_capabilities(
    state: &str,
    is_draft: bool,
    can_update: bool,
    authored: bool,
) -> Capabilities {
    let open = state == "OPEN";
    let not_open = format!(
        "This pull request is {}, so it cannot be reviewed any more.",
        state.to_ascii_lowercase()
    );
    let review = |what: &str| {
        if !open {
            Availability::no(not_open.clone())
        } else if authored {
            Availability::no(format!(
                "You opened this pull request, and GitHub does not let authors {what} their own work."
            ))
        } else {
            Availability::yes()
        }
    };
    let manage = |ok: bool, why: &str| {
        if !can_update {
            Availability::no(
                "Your GitHub account cannot change this pull request. Only its author and people with write access can.",
            )
        } else {
            Availability::when(ok, why)
        }
    };
    Capabilities {
        approve: review("approve"),
        request_changes: review("request changes on"),
        comment: Availability::yes(),
        ready: manage(
            open && is_draft,
            "Only an open draft can be marked ready for review.",
        ),
        draft: manage(
            open && !is_draft,
            "Only an open pull request that is ready for review can go back to draft.",
        ),
        merge: if !open {
            Availability::no(not_open.clone())
        } else if is_draft {
            Availability::no(
                "This pull request is a draft. Mark it ready for review before merging.",
            )
        } else {
            Availability::yes()
        },
        close: manage(open, "Only an open pull request can be closed."),
        reopen: manage(
            state == "CLOSED",
            if state == "MERGED" {
                "A merged pull request cannot be reopened."
            } else {
                "Only a closed pull request can be reopened."
            },
        ),
        failing_logs: Availability::yes(),
    }
}

/// Parses the `data` of [`github_view_query`] into a [`PrView`].
pub(crate) fn parse_github_view(data: &Value) -> R<PrView> {
    let pr = data
        .pointer("/repository/pullRequest")
        .filter(|v| !v.is_null())
        .ok_or_else(|| {
            "GitHub has no such pull request in this repository. It may have been deleted, or the number is wrong. Refresh, then open the pull request again.".to_owned()
        })?;
    let state = str_at(pr, "/state");
    let is_draft = pr.get("isDraft").and_then(Value::as_bool) == Some(true);
    let mut notes = Vec::new();
    let reviews: Vec<TimelineReview> = pr
        .pointer("/reviews/nodes")
        .and_then(Value::as_array)
        .map(|nodes| {
            nodes
                .iter()
                .filter(|r| {
                    let st = str_at(r, "/state");
                    st != "PENDING" && (st != "COMMENTED" || !str_at(r, "/body").trim().is_empty())
                })
                .map(|r| TimelineReview {
                    id: str_at(r, "/id"),
                    author: gh_login(r, "/author/login"),
                    state: str_at(r, "/state"),
                    body: bounded(&str_at(r, "/body"), MAX_BODY_CHARS),
                    submitted_at: opt_str(r, "/submittedAt"),
                    url: opt_str(r, "/url"),
                })
                .collect()
        })
        .unwrap_or_default();
    if pr.pointer("/reviews/totalCount").and_then(Value::as_u64) > Some(100) {
        notes.push("Only the latest 100 reviews are shown. Open the pull request on GitHub for older ones.".to_owned());
    }
    let comments: Vec<ThreadComment> = pr
        .pointer("/comments/nodes")
        .and_then(Value::as_array)
        .map(|nodes| {
            nodes
                .iter()
                .map(|c| ThreadComment {
                    id: str_at(c, "/id"),
                    author: gh_login(c, "/author/login"),
                    body: bounded(&str_at(c, "/body"), MAX_BODY_CHARS),
                    created_at: opt_str(c, "/createdAt"),
                    url: opt_str(c, "/url"),
                })
                .collect()
        })
        .unwrap_or_default();
    if pr.pointer("/comments/totalCount").and_then(Value::as_u64) > Some(100) {
        notes.push("Only the latest 100 comments are shown. Open the pull request on GitHub for older ones.".to_owned());
    }
    let threads = pr
        .pointer("/reviewThreads/nodes")
        .and_then(Value::as_array)
        .map(|n| parse_github_threads(n))
        .unwrap_or_default();
    Ok(PrView {
        forge: "github",
        number: pr.get("number").and_then(Value::as_u64).unwrap_or(0),
        title: str_at(pr, "/title"),
        body: bounded(&str_at(pr, "/body"), MAX_BODY_CHARS),
        url: str_at(pr, "/url"),
        is_draft,
        author: gh_login(pr, "/author/login"),
        head_branch: str_at(pr, "/headRefName"),
        base_branch: str_at(pr, "/baseRefName"),
        mergeable: opt_str(pr, "/mergeable").unwrap_or_else(|| "UNKNOWN".to_owned()),
        review_decision: opt_str(pr, "/reviewDecision"),
        checks: parse_github_checks(pr),
        reviews,
        comments,
        threads,
        capabilities: github_capabilities(
            &state,
            is_draft,
            pr.get("viewerCanUpdate").and_then(Value::as_bool) == Some(true),
            pr.get("viewerDidAuthor").and_then(Value::as_bool) == Some(true),
        ),
        state,
        notes,
        viewer: opt_str(data, "/viewer/login"),
    })
}

fn gh_vars(ctx: &GithubCtx, number: u64) -> Value {
    json!({ "owner": ctx.owner, "name": ctx.repo, "number": number })
}

/// Reads the whole pull request view from GitHub, following review thread pages.
pub(crate) async fn github_view(ctx: &GithubCtx, number: u64) -> R<PrView> {
    let data = github_graphql(ctx, &github_view_query(), gh_vars(ctx, number)).await?;
    let mut view = parse_github_view(&data)?;
    let mut page = data
        .pointer("/repository/pullRequest/reviewThreads/pageInfo")
        .cloned();
    let mut pages = 1;
    while let Some(info) = page.take() {
        if info.get("hasNextPage").and_then(Value::as_bool) != Some(true) {
            break;
        }
        if pages >= MAX_PAGES {
            view.notes.push(format!(
                "Only the first {} review threads are shown. Open the pull request on GitHub for the rest.",
                view.threads.len()
            ));
            break;
        }
        let mut vars = gh_vars(ctx, number);
        vars["after"] = info.get("endCursor").cloned().unwrap_or(Value::Null);
        let more = github_graphql(ctx, &github_threads_query(), vars).await?;
        let nodes = more
            .pointer("/repository/pullRequest/reviewThreads/nodes")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        view.threads.extend(parse_github_threads(&nodes));
        page = more
            .pointer("/repository/pullRequest/reviewThreads/pageInfo")
            .cloned();
        pages += 1;
    }
    Ok(view)
}

async fn github_pr_id(ctx: &GithubCtx, number: u64) -> R<String> {
    let data = github_graphql(ctx, GH_PR_ID_QUERY, gh_vars(ctx, number)).await?;
    opt_str(&data, "/repository/pullRequest/id").ok_or_else(|| {
        "GitHub has no such pull request in this repository. Refresh, then try again.".to_owned()
    })
}

async fn github_rest_text(ctx: &GithubCtx, path: &str, accept: &str) -> R<String> {
    let resp = client()?
        .get(format!("{}{path}", ctx.rest.trim_end_matches('/')))
        .bearer_auth(&ctx.token)
        .header("Accept", accept)
        .header("X-GitHub-Api-Version", "2022-11-28")
        .send()
        .await
        .map_err(|_| {
            "Could not reach GitHub. Your network connection may be down, or a VPN or firewall is blocking api.github.com. Check your connection and try again.".to_owned()
        })?;
    let status = resp.status().as_u16();
    let body = resp.text().await.unwrap_or_default();
    if status != 200 {
        return Err(github_status_error(status, &body));
    }
    Ok(body)
}

/// The pull request's unified diff.
pub(crate) async fn github_diff(ctx: &GithubCtx, number: u64) -> R<String> {
    github_rest_text(
        ctx,
        &format!("/repos/{}/{}/pulls/{number}", ctx.owner, ctx.repo),
        "application/vnd.github.v3.diff",
    )
    .await
}

/// The log of one GitHub Actions job.
pub(crate) async fn github_job_log(ctx: &GithubCtx, job_id: &str) -> R<String> {
    github_rest_text(
        ctx,
        &format!("/repos/{}/{}/actions/jobs/{job_id}/logs", ctx.owner, ctx.repo),
        "application/vnd.github+json",
    )
    .await
    .map_err(|e| {
        if e.contains("HTTP 404") {
            "GitHub has no log for this job. It may still be running, its logs may have expired, or it is not a GitHub Actions job. Open the check's details link instead.".to_owned()
        } else {
            e
        }
    })
}

async fn github_reply(ctx: &GithubCtx, thread: &str, body: &str) -> R<String> {
    github_graphql(
        ctx,
        GH_REPLY_MUTATION,
        json!({ "thread": thread, "body": body }),
    )
    .await?;
    Ok("Reply posted on GitHub.".to_owned())
}

async fn github_resolve(ctx: &GithubCtx, thread: &str, resolved: bool) -> R<String> {
    let query = if resolved {
        GH_RESOLVE_MUTATION
    } else {
        GH_UNRESOLVE_MUTATION
    };
    github_graphql(ctx, query, json!({ "thread": thread })).await?;
    Ok(if resolved {
        "Thread resolved on GitHub."
    } else {
        "Thread reopened on GitHub."
    }
    .to_owned())
}

async fn github_action(ctx: &GithubCtx, number: u64, action: PrAction, body: &str) -> R<String> {
    let pr = github_pr_id(ctx, number).await?;
    let body_or_null = if body.trim().is_empty() {
        Value::Null
    } else {
        json!(body)
    };
    let (query, vars, done) = match action {
        PrAction::Approve => (
            GH_REVIEW_MUTATION,
            json!({ "pr": pr, "event": "APPROVE", "body": body_or_null }),
            "Approved on GitHub.",
        ),
        PrAction::RequestChanges => (
            GH_REVIEW_MUTATION,
            json!({ "pr": pr, "event": "REQUEST_CHANGES", "body": body }),
            "Requested changes on GitHub.",
        ),
        PrAction::Comment => (
            GH_COMMENT_MUTATION,
            json!({ "subject": pr, "body": body }),
            "Comment posted on GitHub.",
        ),
        PrAction::Ready => (
            GH_READY_MUTATION,
            json!({ "pr": pr }),
            "Marked ready for review.",
        ),
        PrAction::Draft => (
            GH_DRAFT_MUTATION,
            json!({ "pr": pr }),
            "Converted to draft.",
        ),
        PrAction::Close => (
            GH_CLOSE_MUTATION,
            json!({ "pr": pr }),
            "Pull request closed.",
        ),
        PrAction::Reopen => (
            GH_REOPEN_MUTATION,
            json!({ "pr": pr }),
            "Pull request reopened.",
        ),
    };
    github_graphql(ctx, query, vars).await?;
    Ok(done.to_owned())
}

// ---------------------------------------------------------------------------------------------
// GitLab
// ---------------------------------------------------------------------------------------------

fn gl_url(ctx: &GitlabCtx, rest: &str) -> String {
    format!(
        "{}/projects/{}{rest}",
        ctx.api_base.trim_end_matches('/'),
        forge::encode_project_path(&ctx.project)
    )
}

fn gl_unreachable(ctx: &GitlabCtx) -> String {
    forge::ForgeError::GitlabUnreachable {
        host: forge::host_from_api_base(&ctx.api_base),
    }
    .to_string()
}

async fn gl_send(
    ctx: &GitlabCtx,
    method: reqwest::Method,
    url: &str,
    body: Option<Value>,
) -> R<(Value, Option<u32>)> {
    let mut req = client()?.request(method, url).gitlab_auth(&ctx.token);
    if let Some(body) = body {
        req = req.json(&body);
    }
    let resp = req.send().await.map_err(|_| gl_unreachable(ctx))?;
    let status = resp.status().as_u16();
    let next = resp
        .headers()
        .get("x-next-page")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().parse::<u32>().ok());
    let text = resp.text().await.unwrap_or_default();
    if !(200..300).contains(&status) {
        return Err(forge::map_status_error(status, &text, &ctx.project).to_string());
    }
    Ok((serde_json::from_str(&text).unwrap_or(Value::Null), next))
}

async fn gl_get(ctx: &GitlabCtx, rest: &str) -> R<Value> {
    gl_send(ctx, reqwest::Method::GET, &gl_url(ctx, rest), None)
        .await
        .map(|(v, _)| v)
}

/// Reads every page (up to [`MAX_PAGES`]) of a GitLab list endpoint.
async fn gl_get_all(ctx: &GitlabCtx, rest: &str) -> R<(Vec<Value>, bool)> {
    let mut out = Vec::new();
    let mut page = 1u32;
    for _ in 0..MAX_PAGES {
        let sep = if rest.contains('?') { '&' } else { '?' };
        let (val, next) = gl_send(
            ctx,
            reqwest::Method::GET,
            &gl_url(ctx, &format!("{rest}{sep}per_page=100&page={page}")),
            None,
        )
        .await?;
        out.extend(val.as_array().cloned().unwrap_or_default());
        match next {
            Some(n) if n > page => page = n,
            _ => return Ok((out, false)),
        }
    }
    Ok((out, true))
}

fn gl_check_state(status: &str, allow_failure: bool) -> (CheckState, String) {
    let state = match status {
        "success" => CheckState::Passed,
        "failed" if allow_failure => CheckState::Skipped,
        "failed" => CheckState::Failed,
        "running" => CheckState::Running,
        "canceled" | "cancelled" | "skipped" | "manual" => CheckState::Skipped,
        _ => CheckState::Pending,
    };
    let conclusion = if status == "failed" && allow_failure {
        "failed (allowed to fail)".to_owned()
    } else {
        status.to_owned()
    };
    (state, conclusion)
}

/// Parses GitLab pipeline jobs into checks; the job id is kept for its log.
pub(crate) fn parse_gitlab_jobs(jobs: &[Value]) -> Vec<PrCheck> {
    jobs.iter()
        .map(|j| {
            let (state, conclusion) = gl_check_state(
                &str_at(j, "/status"),
                j.get("allow_failure").and_then(Value::as_bool) == Some(true),
            );
            let name = str_at(j, "/name");
            let stage = str_at(j, "/stage");
            PrCheck {
                name: if stage.is_empty() {
                    name
                } else {
                    format!("{stage}: {name}")
                },
                state,
                conclusion: Some(conclusion),
                duration_secs: j
                    .get("duration")
                    .and_then(Value::as_f64)
                    .map(|d| d.max(0.0) as u64),
                details_url: opt_str(j, "/web_url"),
                run_id: Some(id_at(j, "/id")).filter(|s| !s.is_empty()),
            }
        })
        .collect()
}

/// Splits GitLab discussions into line threads and timeline comments, taking hunks from `diff`.
pub(crate) fn parse_gitlab_discussions(
    discussions: &[Value],
    diff: &str,
    head_sha: &str,
) -> (Vec<ReviewThread>, Vec<ThreadComment>) {
    let mut threads = Vec::new();
    let mut comments = Vec::new();
    for d in discussions {
        let notes: Vec<&Value> = d
            .get("notes")
            .and_then(Value::as_array)
            .map(|n| {
                n.iter()
                    .filter(|n| n.get("system").and_then(Value::as_bool) != Some(true))
                    .collect()
            })
            .unwrap_or_default();
        let Some(first) = notes.first() else { continue };
        let to_comment = |n: &Value| ThreadComment {
            id: id_at(n, "/id"),
            author: opt_str(n, "/author/username").unwrap_or_else(|| "someone".to_owned()),
            body: bounded(&str_at(n, "/body"), MAX_BODY_CHARS),
            created_at: opt_str(n, "/created_at"),
            url: None,
        };
        let resolvable: Vec<&&Value> = notes
            .iter()
            .filter(|n| n.get("resolvable").and_then(Value::as_bool) == Some(true))
            .collect();
        if d.get("individual_note").and_then(Value::as_bool) == Some(true) && resolvable.is_empty()
        {
            comments.push(to_comment(first));
            continue;
        }
        let position = first.get("position").filter(|p| p.is_object());
        let new_line = position.and_then(|p| u32_at(p, "/new_line"));
        let old_line = position.and_then(|p| u32_at(p, "/old_line"));
        let old_side = new_line.is_none() && old_line.is_some();
        let path = position.and_then(|p| {
            if old_side {
                opt_str(p, "/old_path")
            } else {
                opt_str(p, "/new_path").or_else(|| opt_str(p, "/old_path"))
            }
        });
        let line = new_line.or(old_line);
        let outdated = position
            .and_then(|p| opt_str(p, "/head_sha"))
            .is_some_and(|sha| !head_sha.is_empty() && sha != head_sha);
        let diff_hunk = match (&path, line) {
            (Some(p), Some(l)) if !outdated => hunk_for_line(diff, p, l, old_side),
            _ => String::new(),
        };
        let is_resolved = !resolvable.is_empty()
            && resolvable
                .iter()
                .all(|n| n.get("resolved").and_then(Value::as_bool) == Some(true));
        threads.push(ReviewThread {
            id: id_at(d, "/id"),
            path,
            line: if outdated { None } else { line },
            original_line: line,
            start_line: position.and_then(|p| {
                u32_at(p, "/line_range/start/new_line")
                    .or_else(|| u32_at(p, "/line_range/start/old_line"))
            }),
            side: if old_side { "old" } else { "new" }.to_owned(),
            diff_hunk,
            is_resolved,
            is_outdated: outdated,
            can_reply: true,
            can_resolve: !resolvable.is_empty(),
            resolve_note: resolvable
                .is_empty()
                .then(|| "GitLab marks this comment as not resolvable.".to_owned()),
            comments: notes.iter().map(|n| to_comment(n)).collect(),
        });
    }
    (threads, comments)
}

/// Builds a unified diff from GitLab's per-file diff entries.
pub(crate) fn gitlab_unified_diff(files: &[Value]) -> String {
    let mut out = String::new();
    for f in files {
        let old = str_at(f, "/old_path");
        let new = str_at(f, "/new_path");
        let new_file = f.get("new_file").and_then(Value::as_bool) == Some(true);
        let deleted = f.get("deleted_file").and_then(Value::as_bool) == Some(true);
        out.push_str(&format!("diff --git a/{old} b/{new}\n"));
        if new_file {
            out.push_str("new file mode 100644\n");
        }
        if deleted {
            out.push_str("deleted file mode 100644\n");
        }
        out.push_str(&if new_file {
            "--- /dev/null\n".to_owned()
        } else {
            format!("--- a/{old}\n")
        });
        out.push_str(&if deleted {
            "+++ /dev/null\n".to_owned()
        } else {
            format!("+++ b/{new}\n")
        });
        let body = str_at(f, "/diff");
        out.push_str(&body);
        if !body.ends_with('\n') {
            out.push('\n');
        }
    }
    out
}

/// The merge request's unified diff (from `/diffs`, or `/changes` on GitLab older than 15.7).
pub(crate) async fn gitlab_diff(ctx: &GitlabCtx, iid: u64) -> R<String> {
    match gl_get_all(ctx, &format!("/merge_requests/{iid}/diffs")).await {
        Ok((files, _)) => Ok(gitlab_unified_diff(&files)),
        Err(e) if e.contains("HTTP 404") || e.contains("could not find") => {
            let changes = gl_get(ctx, &format!("/merge_requests/{iid}/changes")).await?;
            Ok(gitlab_unified_diff(
                changes
                    .get("changes")
                    .and_then(Value::as_array)
                    .map(Vec::as_slice)
                    .unwrap_or(&[]),
            ))
        }
        Err(e) => Err(e),
    }
}

fn gitlab_state(raw: &str) -> String {
    match raw {
        "opened" | "locked" => "OPEN",
        "merged" => "MERGED",
        _ => "CLOSED",
    }
    .to_owned()
}

/// Reads the merge request view from GitLab.
pub(crate) async fn gitlab_view(ctx: &GitlabCtx, iid: u64) -> R<PrView> {
    let mr = gl_get(ctx, &format!("/merge_requests/{iid}")).await?;
    let viewer = client()?
        .get(format!("{}/user", ctx.api_base.trim_end_matches('/')))
        .gitlab_auth(&ctx.token)
        .send()
        .await
        .ok()
        .filter(|r| r.status().is_success());
    let viewer = match viewer {
        Some(r) => r
            .json::<Value>()
            .await
            .ok()
            .and_then(|v| opt_str(&v, "/username")),
        None => None,
    };
    let (discussions, more) =
        gl_get_all(ctx, &format!("/merge_requests/{iid}/discussions")).await?;
    let diff = gitlab_diff(ctx, iid).await.unwrap_or_default();
    let head_sha = opt_str(&mr, "/diff_refs/head_sha")
        .or_else(|| opt_str(&mr, "/sha"))
        .unwrap_or_default();
    let (threads, comments) = parse_gitlab_discussions(&discussions, &diff, &head_sha);
    let approvals = gl_get(ctx, &format!("/merge_requests/{iid}/approvals"))
        .await
        .unwrap_or(Value::Null);
    let reviews: Vec<TimelineReview> = approvals
        .get("approved_by")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .map(|e| TimelineReview {
                    id: format!("approval-{}", id_at(e, "/user/id")),
                    author: str_at(e, "/user/username"),
                    state: "APPROVED".to_owned(),
                    body: String::new(),
                    submitted_at: None,
                    url: None,
                })
                .collect()
        })
        .unwrap_or_default();
    let checks = match mr.pointer("/head_pipeline/id").and_then(Value::as_u64) {
        Some(pid) => gl_get_all(ctx, &format!("/pipelines/{pid}/jobs"))
            .await
            .map(|(jobs, _)| parse_gitlab_jobs(&jobs))
            .unwrap_or_default(),
        None => Vec::new(),
    };
    let state = gitlab_state(&str_at(&mr, "/state"));
    let open = state == "OPEN";
    let is_draft = mr
        .get("draft")
        .or_else(|| mr.get("work_in_progress"))
        .and_then(Value::as_bool)
        == Some(true);
    let author = str_at(&mr, "/author/username");
    let authored = viewer.as_deref() == Some(author.as_str());
    let has_approved = approvals.get("user_has_approved").and_then(Value::as_bool) == Some(true);
    let can_approve = approvals.get("user_can_approve").and_then(Value::as_bool) != Some(false);
    let mut notes = Vec::new();
    if more {
        notes.push(
            "Only the first 500 discussions are shown. Open the merge request on GitLab for the rest."
                .to_owned(),
        );
    }
    let not_open = format!(
        "This merge request is {}, so it cannot be reviewed any more.",
        state.to_ascii_lowercase()
    );
    let conflicts = mr.get("has_conflicts").and_then(Value::as_bool) == Some(true);
    Ok(PrView {
        forge: "gitlab",
        number: iid,
        title: str_at(&mr, "/title"),
        body: bounded(&str_at(&mr, "/description"), MAX_BODY_CHARS),
        url: str_at(&mr, "/web_url"),
        is_draft,
        author,
        head_branch: str_at(&mr, "/source_branch"),
        base_branch: str_at(&mr, "/target_branch"),
        mergeable: if conflicts {
            "CONFLICTING"
        } else if str_at(&mr, "/merge_status") == "can_be_merged" {
            "MERGEABLE"
        } else {
            "UNKNOWN"
        }
        .to_owned(),
        review_decision: approvals
            .get("approved")
            .and_then(Value::as_bool)
            .map(|ok| if ok { "APPROVED" } else { "REVIEW_REQUIRED" }.to_owned()),
        checks,
        reviews,
        comments,
        threads,
        capabilities: Capabilities {
            approve: if !open {
                Availability::no(not_open.clone())
            } else if has_approved {
                Availability::no("You already approved this merge request.")
            } else {
                Availability::when(
                    can_approve,
                    "GitLab says you cannot approve this merge request. You may have opened it, or project rules limit who can approve.",
                )
            },
            request_changes: if !open {
                Availability::no(not_open.clone())
            } else {
                Availability::when(
                    !authored,
                    "You opened this merge request, and GitLab does not let authors request changes on their own work.",
                )
            },
            comment: Availability::yes(),
            ready: Availability::when(open && is_draft, "Only an open draft can be marked ready."),
            draft: Availability::when(
                open && !is_draft,
                "Only an open merge request that is ready can go back to draft.",
            ),
            merge: Availability::no(
                "Merging from Noyce works for GitHub and Bitbucket Cloud. Merge this merge request on GitLab.",
            ),
            close: Availability::when(open, "Only an open merge request can be closed."),
            reopen: Availability::when(
                state == "CLOSED",
                if state == "MERGED" {
                    "A merged merge request cannot be reopened."
                } else {
                    "Only a closed merge request can be reopened."
                },
            ),
            failing_logs: Availability::yes(),
        },
        state,
        notes,
        viewer,
    })
}

/// The trace (log) of one GitLab job.
pub(crate) async fn gitlab_job_log(ctx: &GitlabCtx, job_id: &str) -> R<String> {
    let resp = client()?
        .get(gl_url(ctx, &format!("/jobs/{job_id}/trace")))
        .gitlab_auth(&ctx.token)
        .send()
        .await
        .map_err(|_| gl_unreachable(ctx))?;
    let status = resp.status().as_u16();
    let text = resp.text().await.unwrap_or_default();
    if status != 200 {
        return Err(forge::map_status_error(status, &text, &ctx.project).to_string());
    }
    Ok(text)
}

/// GitLab's GraphQL endpoint next to a REST v4 base.
pub(crate) fn gitlab_graphql_url(api_base: &str) -> String {
    let trimmed = api_base.trim_end_matches('/');
    format!(
        "{}/api/graphql",
        trimmed.strip_suffix("/api/v4").unwrap_or(trimmed)
    )
}

pub(crate) const GL_REQUEST_CHANGES_MUTATION: &str = "mutation($projectPath: ID!, $iid: String!) { mergeRequestRequestChanges(input: {projectPath: $projectPath, iid: $iid}) { errors } }";

async fn gitlab_request_changes(ctx: &GitlabCtx, iid: u64) -> R<()> {
    let resp = client()?
        .post(gitlab_graphql_url(&ctx.api_base))
        .bearer_auth(&ctx.token)
        .json(&json!({
            "query": GL_REQUEST_CHANGES_MUTATION,
            "variables": { "projectPath": ctx.project, "iid": iid.to_string() },
        }))
        .send()
        .await
        .map_err(|_| gl_unreachable(ctx))?;
    let status = resp.status().as_u16();
    let text = resp.text().await.unwrap_or_default();
    if status != 200 {
        return Err(forge::map_status_error(status, &text, &ctx.project).to_string());
    }
    let val: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    let mut problems: Vec<String> = val
        .get("errors")
        .and_then(Value::as_array)
        .map(|e| {
            e.iter()
                .filter_map(|x| x.get("message").and_then(Value::as_str).map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    problems.extend(
        val.pointer("/data/mergeRequestRequestChanges/errors")
            .and_then(Value::as_array)
            .map(|e| {
                e.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default(),
    );
    if problems.is_empty() {
        return Ok(());
    }
    let joined = problems.join("; ");
    let older = joined.contains("doesn't exist on type")
        || joined.contains("Field 'mergeRequestRequestChanges'");
    Err(if older {
        format!(
            "This GitLab server ({}) is too old to request changes from outside GitLab. Nothing was posted. Use Request changes on the merge request in GitLab, or leave a comment here.",
            forge::host_from_api_base(&ctx.api_base)
        )
    } else {
        format!(
            "GitLab did not record the change request: {}. Nothing was posted. You may need to be a reviewer on this merge request; add yourself as a reviewer in GitLab, then try again.",
            joined.chars().take(240).collect::<String>()
        )
    })
}

async fn gitlab_reply(ctx: &GitlabCtx, iid: u64, discussion: &str, body: &str) -> R<String> {
    gl_send(
        ctx,
        reqwest::Method::POST,
        &gl_url(
            ctx,
            &format!("/merge_requests/{iid}/discussions/{discussion}/notes"),
        ),
        Some(json!({ "body": body })),
    )
    .await?;
    Ok("Reply posted on GitLab.".to_owned())
}

async fn gitlab_resolve(ctx: &GitlabCtx, iid: u64, discussion: &str, resolved: bool) -> R<String> {
    gl_send(
        ctx,
        reqwest::Method::PUT,
        &gl_url(
            ctx,
            &format!("/merge_requests/{iid}/discussions/{discussion}?resolved={resolved}"),
        ),
        None,
    )
    .await?;
    Ok(if resolved {
        "Thread resolved on GitLab."
    } else {
        "Thread reopened on GitLab."
    }
    .to_owned())
}

async fn gitlab_note(ctx: &GitlabCtx, iid: u64, body: &str) -> R<()> {
    gl_send(
        ctx,
        reqwest::Method::POST,
        &gl_url(ctx, &format!("/merge_requests/{iid}/notes")),
        Some(json!({ "body": body })),
    )
    .await
    .map(|_| ())
}

async fn gitlab_action(ctx: &GitlabCtx, iid: u64, action: PrAction, body: &str) -> R<String> {
    let body = body.trim();
    match action {
        PrAction::Approve => {
            forge::gitlab_approve_mr(&ctx.api_base, &ctx.project, iid, &ctx.token, false)
                .await
                .map_err(|e| e.to_string())?;
            if !body.is_empty() {
                gitlab_note(ctx, iid, body).await.map_err(|e| {
                    format!("Approved on GitLab, but the comment was not posted: {e}")
                })?;
            }
            Ok("Approved on GitLab.".to_owned())
        }
        PrAction::RequestChanges => {
            gitlab_request_changes(ctx, iid).await?;
            gitlab_note(ctx, iid, body).await.map_err(|e| {
                format!("Requested changes on GitLab, but the comment was not posted: {e}")
            })?;
            Ok("Requested changes on GitLab.".to_owned())
        }
        PrAction::Comment => {
            gitlab_note(ctx, iid, body).await?;
            Ok("Comment posted on GitLab.".to_owned())
        }
        PrAction::Ready | PrAction::Draft => {
            let draft = action == PrAction::Draft;
            forge::gitlab_set_draft(&ctx.api_base, &ctx.project, iid, &ctx.token, draft)
                .await
                .map_err(|e| e.to_string())?;
            Ok(if draft {
                "Moved back to draft."
            } else {
                "Marked ready."
            }
            .to_owned())
        }
        PrAction::Close | PrAction::Reopen => {
            let event = if action == PrAction::Close {
                "close"
            } else {
                "reopen"
            };
            gl_send(
                ctx,
                reqwest::Method::PUT,
                &gl_url(ctx, &format!("/merge_requests/{iid}")),
                Some(json!({ "state_event": event })),
            )
            .await?;
            Ok(if action == PrAction::Close {
                "Merge request closed."
            } else {
                "Merge request reopened."
            }
            .to_owned())
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Bitbucket Cloud
// ---------------------------------------------------------------------------------------------

fn bb_url(ctx: &BitbucketCtx, number: u64, rest: &str) -> R<String> {
    let (ws, repo) = forge::split_bitbucket_repo(&ctx.project).map_err(|e| e.to_string())?;
    Ok(format!(
        "{}/repositories/{}/{}/pullrequests/{number}{rest}",
        ctx.api_base.trim_end_matches('/'),
        forge::encode_uri_component(ws),
        forge::encode_uri_component(repo)
    ))
}

fn bb_unreachable() -> String {
    forge::ForgeError::BitbucketUnreachable {
        host: forge::BITBUCKET_HOST.to_owned(),
    }
    .to_string()
}

async fn bb_send(
    ctx: &BitbucketCtx,
    method: reqwest::Method,
    url: &str,
    body: Option<Value>,
    scope: &str,
    action: &str,
) -> R<String> {
    let mut req = client()?.request(method, url);
    // Without a saved account (only in the live read-only test) public repositories are read
    // anonymously; the app always has credentials here.
    if !ctx.user.is_empty() {
        req = req.bitbucket_auth(&ctx.user, &ctx.token);
    }
    if let Some(body) = body {
        req = req.json(&body);
    }
    let resp = req.send().await.map_err(|_| bb_unreachable())?;
    let status = resp.status().as_u16();
    let text = resp.text().await.unwrap_or_default();
    if !(200..300).contains(&status) {
        return Err(
            forge::map_bitbucket_status_error(status, &text, &ctx.project, scope, action)
                .to_string(),
        );
    }
    Ok(text)
}

async fn bb_get(ctx: &BitbucketCtx, url: &str) -> R<Value> {
    let text = bb_send(
        ctx,
        reqwest::Method::GET,
        url,
        None,
        "read:pullrequest:bitbucket",
        "read the pull request",
    )
    .await?;
    serde_json::from_str(&text).map_err(|_| {
        "Bitbucket answered with something that is not JSON. Try again in a moment.".to_owned()
    })
}

/// Follows Bitbucket's `next` links (up to [`MAX_PAGES`]) and returns every `values` entry.
async fn bb_get_all(ctx: &BitbucketCtx, first: String) -> R<(Vec<Value>, bool)> {
    let mut out = Vec::new();
    let mut url = Some(first);
    for _ in 0..MAX_PAGES {
        let Some(current) = url.take() else {
            return Ok((out, false));
        };
        let page = bb_get(ctx, &current).await?;
        out.extend(
            page.get("values")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default(),
        );
        url = opt_str(&page, "/next");
    }
    Ok((out, url.is_some()))
}

fn bb_author(c: &Value) -> String {
    opt_str(c, "/user/nickname")
        .or_else(|| opt_str(c, "/user/display_name"))
        .unwrap_or_else(|| "someone".to_owned())
}

/// Groups Bitbucket comments into inline threads (by root comment) and timeline comments.
pub(crate) fn parse_bitbucket_comments(
    values: &[Value],
    diff: &str,
) -> (Vec<ReviewThread>, Vec<ThreadComment>) {
    let live: Vec<&Value> = values
        .iter()
        .filter(|c| c.get("deleted").and_then(Value::as_bool) != Some(true))
        .collect();
    let parent_of = |c: &Value| c.pointer("/parent/id").and_then(Value::as_u64);
    let by_id: std::collections::HashMap<u64, &Value> = live
        .iter()
        .filter_map(|c| c.get("id").and_then(Value::as_u64).map(|id| (id, *c)))
        .collect();
    let root_of = |c: &Value| {
        let mut cur = c;
        for _ in 0..50 {
            match parent_of(cur).and_then(|p| by_id.get(&p)) {
                Some(p) => cur = p,
                None => break,
            }
        }
        cur.get("id").and_then(Value::as_u64).unwrap_or(0)
    };
    let to_comment = |c: &Value| ThreadComment {
        id: id_at(c, "/id"),
        author: bb_author(c),
        body: bounded(&str_at(c, "/content/raw"), MAX_BODY_CHARS),
        created_at: opt_str(c, "/created_on"),
        url: opt_str(c, "/links/html/href"),
    };
    let mut threads: Vec<ReviewThread> = Vec::new();
    let mut comments = Vec::new();
    for c in &live {
        if parent_of(c).is_some_and(|p| by_id.contains_key(&p)) {
            continue;
        }
        let Some(inline) = c.get("inline").filter(|i| i.is_object()) else {
            comments.push(to_comment(c));
            continue;
        };
        let id = c.get("id").and_then(Value::as_u64).unwrap_or(0);
        let to = u32_at(inline, "/to");
        let from = u32_at(inline, "/from");
        let old_side = to.is_none() && from.is_some();
        let line = to.or(from);
        let path = opt_str(inline, "/path");
        let outdated = inline.get("outdated").and_then(Value::as_bool) == Some(true);
        let mut members: Vec<&Value> = live.iter().copied().filter(|m| root_of(m) == id).collect();
        members.sort_by_key(|m| str_at(m, "/created_on"));
        threads.push(ReviewThread {
            id: id.to_string(),
            line: if outdated { None } else { line },
            original_line: line,
            start_line: u32_at(inline, "/start_to").or_else(|| u32_at(inline, "/start_from")),
            side: if old_side { "old" } else { "new" }.to_owned(),
            diff_hunk: match (&path, line) {
                (Some(p), Some(l)) if !outdated => hunk_for_line(diff, p, l, old_side),
                _ => String::new(),
            },
            path,
            is_resolved: c.get("resolution").is_some_and(|r| !r.is_null()),
            is_outdated: outdated,
            can_reply: true,
            can_resolve: true,
            resolve_note: None,
            comments: members.iter().map(|m| to_comment(m)).collect(),
        });
    }
    // Replies to timeline comments read as comments in order.
    for c in &live {
        if parent_of(c).is_some_and(|p| by_id.contains_key(&p)) {
            let root_inline = by_id
                .get(&root_of(c))
                .is_some_and(|r| r.get("inline").is_some_and(Value::is_object));
            if !root_inline {
                comments.push(to_comment(c));
            }
        }
    }
    comments.sort_by(|a, b| a.created_at.cmp(&b.created_at));
    (threads, comments)
}

fn bb_check_state(raw: &str) -> CheckState {
    match raw.to_ascii_uppercase().as_str() {
        "SUCCESSFUL" => CheckState::Passed,
        "FAILED" => CheckState::Failed,
        "INPROGRESS" => CheckState::Running,
        "STOPPED" | "EXPIRED" => CheckState::Skipped,
        _ => CheckState::Pending,
    }
}

/// The pull request's unified diff.
pub(crate) async fn bitbucket_diff(ctx: &BitbucketCtx, number: u64) -> R<String> {
    bb_send(
        ctx,
        reqwest::Method::GET,
        &bb_url(ctx, number, "/diff")?,
        None,
        "read:pullrequest:bitbucket",
        "read the diff",
    )
    .await
}

/// Reads the pull request view from Bitbucket Cloud.
pub(crate) async fn bitbucket_view(ctx: &BitbucketCtx, number: u64) -> R<PrView> {
    let pr = bb_get(ctx, &bb_url(ctx, number, "")?).await?;
    let viewer = bb_get(ctx, &format!("{}/user", ctx.api_base.trim_end_matches('/')))
        .await
        .ok();
    let viewer_uuid = viewer.as_ref().and_then(|v| opt_str(v, "/uuid"));
    let (values, more) = bb_get_all(ctx, bb_url(ctx, number, "/comments?pagelen=100")?).await?;
    let diff = bitbucket_diff(ctx, number).await.unwrap_or_default();
    let (threads, comments) = parse_bitbucket_comments(&values, &diff);
    let statuses = bb_get(ctx, &bb_url(ctx, number, "/statuses?pagelen=50")?)
        .await
        .map(|v| {
            v.get("values")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default()
        })
        .unwrap_or_default();
    let checks = statuses
        .iter()
        .map(|s| {
            let raw = str_at(s, "/state");
            PrCheck {
                name: opt_str(s, "/name")
                    .or_else(|| opt_str(s, "/key"))
                    .unwrap_or_else(|| "Build".to_owned()),
                state: bb_check_state(&raw),
                conclusion: Some(raw.to_ascii_lowercase()).filter(|s| !s.is_empty()),
                duration_secs: None,
                details_url: opt_str(s, "/url"),
                run_id: None,
            }
        })
        .collect();
    let participants = pr
        .get("participants")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let reviews: Vec<TimelineReview> = participants
        .iter()
        .filter_map(|p| {
            let state = match (
                p.get("approved").and_then(Value::as_bool) == Some(true),
                str_at(p, "/state").as_str(),
            ) {
                (true, _) | (_, "approved") => "APPROVED",
                (_, "changes_requested") => "CHANGES_REQUESTED",
                _ => return None,
            };
            Some(TimelineReview {
                id: format!("participant-{}", str_at(p, "/user/uuid")),
                author: bb_author(p),
                state: state.to_owned(),
                body: String::new(),
                submitted_at: opt_str(p, "/participated_on"),
                url: None,
            })
        })
        .collect();
    let raw_state = str_at(&pr, "/state");
    let state = match raw_state.as_str() {
        "OPEN" => "OPEN",
        "MERGED" => "MERGED",
        _ => "CLOSED",
    }
    .to_owned();
    let open = state == "OPEN";
    let is_draft = pr.get("draft").and_then(Value::as_bool) == Some(true);
    let authored = viewer_uuid.is_some() && opt_str(&pr, "/author/uuid") == viewer_uuid;
    let mine = |want: &str| {
        participants.iter().any(|p| {
            viewer_uuid.is_some()
                && opt_str(p, "/user/uuid") == viewer_uuid
                && (str_at(p, "/state") == want
                    || (want == "approved"
                        && p.get("approved").and_then(Value::as_bool) == Some(true)))
        })
    };
    let not_open = format!(
        "This pull request is {}, so it cannot be reviewed any more.",
        raw_state.to_ascii_lowercase()
    );
    let review = |what: &str, done: bool, done_msg: &str| {
        if !open {
            Availability::no(not_open.clone())
        } else if authored {
            Availability::no(format!(
                "You opened this pull request, and Bitbucket does not let authors {what} their own work."
            ))
        } else if done {
            Availability::no(done_msg.to_owned())
        } else {
            Availability::yes()
        }
    };
    let mut notes = Vec::new();
    if more {
        notes.push("Only the first 500 comments are shown. Open the pull request on Bitbucket for the rest.".to_owned());
    }
    Ok(PrView {
        forge: "bitbucket",
        number,
        title: str_at(&pr, "/title"),
        body: bounded(&str_at(&pr, "/description"), MAX_BODY_CHARS),
        url: str_at(&pr, "/links/html/href"),
        is_draft,
        author: bb_author(&json!({ "user": pr.get("author").cloned().unwrap_or(Value::Null) })),
        head_branch: str_at(&pr, "/source/branch/name"),
        base_branch: str_at(&pr, "/destination/branch/name"),
        mergeable: "UNKNOWN".to_owned(),
        review_decision: None,
        checks,
        reviews,
        comments,
        threads,
        capabilities: Capabilities {
            approve: review(
                "approve",
                mine("approved"),
                "You already approved this pull request.",
            ),
            request_changes: review(
                "request changes on",
                mine("changes_requested"),
                "You already requested changes on this pull request.",
            ),
            comment: Availability::yes(),
            ready: Availability::when(
                open && is_draft,
                "Only an open draft can be marked ready for review.",
            ),
            draft: Availability::when(
                open && !is_draft,
                "Only an open pull request that is ready for review can go back to draft.",
            ),
            merge: if !open {
                Availability::no(not_open.clone())
            } else if is_draft {
                Availability::no(
                    "This pull request is a draft. Mark it ready for review before merging.",
                )
            } else {
                Availability::yes()
            },
            close: Availability::when(open, "Only an open pull request can be declined."),
            reopen: Availability::no(
                "Bitbucket Cloud cannot reopen a declined pull request. Open a new pull request from the same branch instead.",
            ),
            failing_logs: Availability::no(
                "Bitbucket does not give build logs to other apps. Open the check on Bitbucket to read its log.",
            ),
        },
        state,
        notes,
        viewer: viewer
            .as_ref()
            .and_then(|v| opt_str(v, "/nickname").or_else(|| opt_str(v, "/display_name"))),
    })
}

async fn bitbucket_comment(
    ctx: &BitbucketCtx,
    number: u64,
    body: &str,
    parent: Option<u64>,
) -> R<()> {
    let mut payload = json!({ "content": { "raw": body } });
    if let Some(p) = parent {
        payload["parent"] = json!({ "id": p });
    }
    bb_send(
        ctx,
        reqwest::Method::POST,
        &bb_url(ctx, number, "/comments")?,
        Some(payload),
        "write:pullrequest:bitbucket",
        "post the comment",
    )
    .await
    .map(|_| ())
}

async fn bitbucket_resolve(
    ctx: &BitbucketCtx,
    number: u64,
    root: u64,
    resolved: bool,
) -> R<String> {
    let method = if resolved {
        reqwest::Method::POST
    } else {
        reqwest::Method::DELETE
    };
    bb_send(
        ctx,
        method,
        &bb_url(ctx, number, &format!("/comments/{root}/resolve"))?,
        None,
        "write:pullrequest:bitbucket",
        if resolved {
            "resolve the thread"
        } else {
            "reopen the thread"
        },
    )
    .await
    .map_err(|e| {
        if e.contains("HTTP 409") || e.to_ascii_lowercase().contains("already") {
            "Bitbucket says this thread is already in that state. Refresh to see the current state."
                .to_owned()
        } else {
            e
        }
    })?;
    Ok(if resolved {
        "Thread resolved on Bitbucket."
    } else {
        "Thread reopened on Bitbucket."
    }
    .to_owned())
}

async fn bitbucket_action(
    ctx: &BitbucketCtx,
    number: u64,
    action: PrAction,
    body: &str,
) -> R<String> {
    let body = body.trim();
    let then_comment = |done: &'static str| async move {
        if !body.is_empty() {
            bitbucket_comment(ctx, number, body, None)
                .await
                .map_err(|e| format!("{done}, but the comment was not posted: {e}"))?;
        }
        Ok::<String, String>(format!("{done}."))
    };
    match action {
        PrAction::Approve => {
            forge::bitbucket_approve_pr(&ctx.api_base, &ctx.project, number, &ctx.user, &ctx.token, false)
                .await
                .map_err(|e| e.to_string())?;
            then_comment("Approved on Bitbucket").await
        }
        PrAction::RequestChanges => {
            bb_send(
                ctx,
                reqwest::Method::POST,
                &bb_url(ctx, number, "/request-changes")?,
                None,
                "write:pullrequest:bitbucket",
                "request changes",
            )
            .await?;
            then_comment("Requested changes on Bitbucket").await
        }
        PrAction::Comment => {
            bitbucket_comment(ctx, number, body, None).await?;
            Ok("Comment posted on Bitbucket.".to_owned())
        }
        PrAction::Ready | PrAction::Draft => {
            let draft = action == PrAction::Draft;
            forge::bitbucket_set_draft(&ctx.api_base, &ctx.project, number, &ctx.user, &ctx.token, draft)
                .await
                .map_err(|e| e.to_string())?;
            Ok(if draft {
                "Moved back to draft."
            } else {
                "Marked ready for review."
            }
            .to_owned())
        }
        PrAction::Close => {
            bb_send(
                ctx,
                reqwest::Method::POST,
                &bb_url(ctx, number, "/decline")?,
                None,
                "write:pullrequest:bitbucket",
                "decline the pull request",
            )
            .await?;
            Ok("Pull request declined.".to_owned())
        }
        PrAction::Reopen => Err(
            "Bitbucket Cloud cannot reopen a declined pull request. Open a new pull request from the same branch instead.".to_owned(),
        ),
    }
}

// ---------------------------------------------------------------------------------------------
// Dispatch
// ---------------------------------------------------------------------------------------------

/// Reads the pull request view.
pub(crate) async fn view(ctx: &ForgeCtx, number: u64) -> R<PrView> {
    match ctx {
        ForgeCtx::Github(c) => github_view(c, number).await,
        ForgeCtx::Gitlab(c) => gitlab_view(c, number).await,
        ForgeCtx::Bitbucket(c) => bitbucket_view(c, number).await,
    }
}

/// Reads the pull request's unified diff, capped at [`MAX_DIFF_BYTES`].
pub(crate) async fn diff(ctx: &ForgeCtx, number: u64) -> R<(String, bool)> {
    let full = match ctx {
        ForgeCtx::Github(c) => github_diff(c, number).await?,
        ForgeCtx::Gitlab(c) => gitlab_diff(c, number).await?,
        ForgeCtx::Bitbucket(c) => bitbucket_diff(c, number).await?,
    };
    if full.len() <= MAX_DIFF_BYTES {
        return Ok((full, false));
    }
    let mut cut = MAX_DIFF_BYTES;
    while !full.is_char_boundary(cut) {
        cut -= 1;
    }
    let end = full[..cut].rfind("\ndiff --git ").map_or(cut, |i| i + 1);
    Ok((full[..end].to_owned(), true))
}

fn valid_thread_id(ctx: &ForgeCtx, id: &str) -> bool {
    let ok_len = !id.is_empty() && id.len() <= 200;
    match ctx {
        ForgeCtx::Github(_) => {
            ok_len
                && id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_-=".contains(&b))
        }
        ForgeCtx::Gitlab(_) => ok_len && id.bytes().all(|b| b.is_ascii_alphanumeric()),
        ForgeCtx::Bitbucket(_) => ok_len && id.bytes().all(|b| b.is_ascii_digit()),
    }
}

fn check_body(body: &str) -> R<()> {
    if body.trim().is_empty() {
        return Err(
            "Write something first. The forge does not accept an empty comment.".to_owned(),
        );
    }
    if body.chars().count() > MAX_SEND_CHARS {
        return Err(format!(
            "This text is too long ({} characters). Forges accept up to {MAX_SEND_CHARS}. Shorten it, then send again.",
            body.chars().count()
        ));
    }
    Ok(())
}

/// Posts a reply in a review thread.
pub(crate) async fn reply(ctx: &ForgeCtx, number: u64, thread: &str, body: &str) -> R<String> {
    check_body(body)?;
    if !valid_thread_id(ctx, thread) {
        return Err(
            "This review thread id is not valid. Refresh the pull request, then reply again."
                .to_owned(),
        );
    }
    match ctx {
        ForgeCtx::Github(c) => github_reply(c, thread, body).await,
        ForgeCtx::Gitlab(c) => gitlab_reply(c, number, thread, body).await,
        ForgeCtx::Bitbucket(c) => {
            let root = thread.parse::<u64>().map_err(|_| {
                "This review thread id is not valid. Refresh, then reply again.".to_owned()
            })?;
            bitbucket_comment(c, number, body, Some(root)).await?;
            Ok("Reply posted on Bitbucket.".to_owned())
        }
    }
}

/// Resolves (or reopens) a review thread.
pub(crate) async fn resolve(
    ctx: &ForgeCtx,
    number: u64,
    thread: &str,
    resolved: bool,
) -> R<String> {
    if !valid_thread_id(ctx, thread) {
        return Err(
            "This review thread id is not valid. Refresh the pull request, then try again."
                .to_owned(),
        );
    }
    match ctx {
        ForgeCtx::Github(c) => github_resolve(c, thread, resolved).await,
        ForgeCtx::Gitlab(c) => gitlab_resolve(c, number, thread, resolved).await,
        ForgeCtx::Bitbucket(c) => {
            let root = thread.parse::<u64>().map_err(|_| {
                "This review thread id is not valid. Refresh, then try again.".to_owned()
            })?;
            bitbucket_resolve(c, number, root, resolved).await
        }
    }
}

/// Runs a review action on the whole pull request.
pub(crate) async fn action(ctx: &ForgeCtx, number: u64, action: PrAction, body: &str) -> R<String> {
    if action.needs_body() || body.chars().count() > MAX_SEND_CHARS {
        check_body(body)?;
    }
    match ctx {
        ForgeCtx::Github(c) => github_action(c, number, action, body).await,
        ForgeCtx::Gitlab(c) => gitlab_action(c, number, action, body).await,
        ForgeCtx::Bitbucket(c) => bitbucket_action(c, number, action, body).await,
    }
}

/// Reads and trims the log of a failing check.
pub(crate) async fn check_log(ctx: &ForgeCtx, job_id: &str) -> R<String> {
    if !crate::pr_loop::is_valid_run_id(job_id) {
        return Err("This check has no job id Noyce can read a log for. Open the check's details link instead.".to_owned());
    }
    let raw = match ctx {
        ForgeCtx::Github(c) => github_job_log(c, job_id).await?,
        ForgeCtx::Gitlab(c) => gitlab_job_log(c, job_id).await?,
        ForgeCtx::Bitbucket(_) => {
            return Err("Bitbucket does not give build logs to other apps. Open the check on Bitbucket to read its log.".to_owned());
        }
    };
    Ok(crate::pr_loop::trim_failure_log(
        &raw,
        MAX_LOG_LINES,
        MAX_LOG_CHARS,
    ))
}

/// Failed checks an agent gets the end of the log of, in one answer.
const MAX_LOGS: usize = 3;

/// The checks of a pull request for an agent: failed ones first, each with the end of its log.
pub(crate) async fn checks(ctx: &ForgeCtx, number: u64) -> R<Value> {
    let mut pr = view(ctx, number).await?;
    pr.checks
        .sort_by_key(|check| check.state != CheckState::Failed);
    let mut checks = Vec::new();
    for (at, check) in pr.checks.iter().enumerate() {
        let mut line = json!({
            "name": check.name,
            "state": check.state,
            "conclusion": check.conclusion,
            "seconds": check.duration_secs,
            "url": check.details_url,
        });
        if check.state == CheckState::Failed && at < MAX_LOGS {
            let log = check_log(ctx, check.run_id.as_deref().unwrap_or_default()).await;
            line["log"] = json!(log.unwrap_or_else(|why| why));
        }
        checks.push(line);
    }
    Ok(json!({
        "number": number,
        "title": pr.title,
        "url": pr.url,
        "state": pr.state,
        "head": pr.head_branch,
        "checks": checks,
    }))
}

fn error(message: impl Into<String>) -> Value {
    json!({ "type": "error", "message": message.into() })
}

/// Handles `pr_review_*` commands from the app and Remote.
pub(crate) async fn remote_command(db: &Arc<Mutex<Database>>, request: &Value) -> Value {
    let kind = request.get("type").and_then(Value::as_str).unwrap_or("");
    let session = request
        .get("session_id")
        .and_then(Value::as_str)
        .unwrap_or("");
    let Some(number) = request
        .get("number")
        .and_then(Value::as_u64)
        .filter(|n| *n > 0)
    else {
        return error(
            "No pull request number was given. Open the pull request again from Overview or the Git pane.",
        );
    };
    let requested_profile_id = request
        .get("profile_id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let folder = crate::workspace_files::session_workspace(db, session).await;
    let (workspace, (profile_id, profile_name)) = {
        let guard = db.lock().await;
        match folder {
            Ok(path) => {
                let resolved_profile = requested_profile_id
                    .and_then(|pid| {
                        guard
                            .get_profile(pid)
                            .ok()
                            .flatten()
                            .map(|p| (p.id, p.name))
                    })
                    .unwrap_or_else(|| {
                        crate::profiles::session_or_workspace_profile(
                            &guard,
                            Some(session),
                            Some(&path),
                        )
                    });
                (path, resolved_profile)
            }
            Err(message) => {
                return error(format!(
                    "Could not find this chat's project folder ({message}). Reopen the chat from its project, then try again."
                ));
            }
        }
    };
    let ctx = match forge_for_workspace_in_profile(&workspace, &profile_id, &profile_name).await {
        Ok(ctx) => ctx,
        Err(message) => return error(message),
    };
    let text = |key: &str| {
        request
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned()
    };
    let ack = |result: R<String>| match result {
        Ok(message) => {
            json!({ "type": "pr_review_ack", "session_id": session, "number": number, "message": message })
        }
        Err(message) => error(message),
    };
    match kind {
        "pr_review_view" => match view(&ctx, number).await {
            Ok(pr) => json!({ "type": "pr_review_view", "session_id": session, "pr": pr }),
            Err(message) => error(message),
        },
        "pr_review_diff" => match diff(&ctx, number).await {
            Ok((diff, truncated)) => {
                json!({ "type": "pr_review_diff", "session_id": session, "number": number, "diff": diff, "truncated": truncated })
            }
            Err(message) => error(message),
        },
        "pr_review_reply" => ack(reply(&ctx, number, &text("thread_id"), &text("body")).await),
        "pr_review_resolve" => {
            let resolved = request
                .get("resolved")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            ack(resolve(&ctx, number, &text("thread_id"), resolved).await)
        }
        "pr_review_action" => match PrAction::parse(&text("action")) {
            Some(act) => ack(action(&ctx, number, act, &text("body")).await),
            None => error("Unknown pull request action. Update Noyce, then try again."),
        },
        "pr_review_check_log" => match check_log(&ctx, &text("job_id")).await {
            Ok(log) => json!({ "type": "pr_review_check_log", "session_id": session, "log": log }),
            Err(message) => error(message),
        },
        _ => error("Unknown pull request review request. Update Noyce, then try again."),
    }
}

#[cfg(test)]
#[path = "pr_review_tests.rs"]
mod tests;
