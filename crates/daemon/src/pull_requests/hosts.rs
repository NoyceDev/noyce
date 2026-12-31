//! Reads the open pull requests of many repositories from GitHub, GitLab and Bitbucket with as few
//! requests as each host allows, and says how long to wait before asking again.

use crate::connections::{self, Endpoints, Provider};
use crate::repo_list::{ApiAuth, ListSource};
use futures_util::{StreamExt as _, stream};
use noyce_store::Database;
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Mutex;

/// The page never asks a host more often than this.
pub(super) const MINUTE: Duration = Duration::from_secs(60);
/// The longest a host's own "come back later" is followed.
const LONGEST: Duration = Duration::from_secs(3600);
/// How long to leave a host alone that asked to slow down without saying for how long.
const SLOW_DOWN: Duration = Duration::from_secs(600);
/// GitHub gives an account 5000 points an hour, shared with `gh` and the agents. Waiting this long
/// per point spent keeps the page under a fifth of them.
const PER_GITHUB_POINT: Duration = Duration::from_secs(4);
/// Bitbucket gives an account 1000 requests an hour: the page keeps to about half.
const PER_BITBUCKET_REQUEST: Duration = Duration::from_secs(7);
/// Pull requests listed per repository, newest change first.
const PER_REPO: usize = 30;
/// Repositories asked about in one GitHub or GitLab query. GitLab refuses a query over a
/// complexity of 250; one repository costs about 45.
const GITHUB_BATCH: usize = 10;
const GITLAB_BATCH: usize = 4;
/// Bitbucket needs one request for each pull request's checks: only this many are read.
const BITBUCKET_CHECKS: usize = 15;
/// Requests one host answers at the same time: a person with many repositories does not wait for
/// each batch in turn.
const AT_ONCE: usize = 4;

/// One open pull request as a host reports it. What it did not say is `None` or `unknown`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(super) struct Pr {
    /// `owner/name` as the host spells it.
    pub repo: String,
    pub number: u64,
    pub title: String,
    pub url: String,
    pub draft: bool,
    pub author: String,
    /// Opened by the account the host was asked as.
    pub mine: bool,
    /// That account, or a team it is in, is asked for a review.
    pub review_requested: bool,
    pub created_at: String,
    pub updated_at: String,
    /// `passing`, `failing`, `running`, `waiting`, `stopped`, `none` or `unknown`.
    pub checks: &'static str,
    /// `approved`, `changes_requested`, `waiting` or `none`.
    pub review: &'static str,
    /// Whether it conflicts with its target branch, when the host says.
    pub conflicts: Option<bool>,
    pub source_branch: String,
    pub target_branch: String,
    /// It comes from another repository, so its branch is not one of this repository's.
    pub fork: bool,
}

/// Why a host could not be read, and how long it asked to be left alone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Failure {
    /// `sign_in`, `rate_limited`, `refused`, `unreachable` or `error`.
    pub code: &'static str,
    pub message: String,
    pub wait: Option<Duration>,
}

impl Failure {
    fn new(code: &'static str, message: String) -> Self {
        Self {
            code,
            message,
            wait: None,
        }
    }

    fn slow_down(name: &str, wait: Option<Duration>) -> Self {
        Self {
            code: "rate_limited",
            message: format!("{name} asked Noyce to slow down. It is asked again later by itself."),
            wait: Some(wait.unwrap_or(SLOW_DOWN).clamp(MINUTE, LONGEST)),
        }
    }

    /// A read that did not end in time.
    pub(super) fn too_slow(name: &str) -> Self {
        Self::new(
            "unreachable",
            format!("{name} did not answer in time. It is asked again later by itself."),
        )
    }

    fn odd(name: &str) -> Self {
        Self::new(
            "error",
            format!("{name} sent a reply Noyce could not read. Try again in a minute."),
        )
    }
}

/// What one read of a host found.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Read {
    pub prs: Vec<Pr>,
    /// Repositories the host did not show to this sign-in.
    pub unseen: Vec<String>,
    /// Repositories with more open pull requests than were listed, and how many they have.
    pub more: Vec<(String, u64)>,
    /// How long to wait before the next read.
    pub wait: Duration,
}

impl Read {
    /// Adds a pull request once, however many queries named it.
    fn add(&mut self, pr: Pr) {
        match self.prs.iter_mut().find(|known| known.url == pr.url) {
            Some(known) => {
                known.mine |= pr.mine;
                known.review_requested |= pr.review_requested;
            }
            None => self.prs.push(pr),
        }
    }
}

/// Which repositories to read, on which host and as whom.
#[derive(Debug, Clone)]
pub(super) struct Ask {
    pub profile: String,
    pub provider: Provider,
    pub host: String,
    pub repos: BTreeSet<String>,
    /// Project folders inside running WSL distributions: the `gh` there may be the one that is signed in.
    pub wsl: Vec<PathBuf>,
}

/// Reads one host with the sign-in Noyce already has for it.
pub(super) async fn read(
    db: &Arc<Mutex<Database>>,
    ask: &Ask,
    endpoints: &Endpoints,
) -> Result<Read, Failure> {
    let sign_in = |message: String| Failure::new("sign_in", message);
    match ask.provider {
        Provider::Github => {
            let first =
                crate::repo_list::resolve_source(db, &ask.profile, ask.provider, endpoints).await;
            github(first.map_err(sign_in), &ask.wsl, &ask.repos).await
        }
        Provider::Gitlab => {
            let source = gitlab_source(db, ask, endpoints).await.map_err(sign_in)?;
            gitlab(&source, &ask.repos).await
        }
        _ => {
            let source =
                crate::repo_list::resolve_source(db, &ask.profile, ask.provider, endpoints)
                    .await
                    .map_err(sign_in)?;
            bitbucket(&source, &ask.repos).await
        }
    }
}

/// The sign-in for exactly the GitLab server asked about: a token never goes to another one.
async fn gitlab_source(
    db: &Arc<Mutex<Database>>,
    ask: &Ask,
    endpoints: &Endpoints,
) -> Result<ListSource, String> {
    let saved = crate::forge::load_saved_gitlab_config_for_profile(&ask.profile)
        .map(|cfg| crate::repo_list::pasted_gitlab(&cfg))
        .filter(|source| source.git_host == ask.host);
    if ask.host == crate::forge::DEFAULT_GITLAB_HOST
        && let Some(bearer) =
            connections::access_token_with(db, &ask.profile, Provider::Gitlab, endpoints)
                .await
                .map_err(|error| error.to_string())?
    {
        return Ok(ListSource {
            provider: Provider::Gitlab,
            api_base: endpoints.gitlab_api.clone(),
            git_host: ask.host.clone(),
            auth: ApiAuth::Bearer(bearer.token),
            via: "connection",
        });
    }
    saved.ok_or_else(|| crate::repo_list::missing(Provider::Gitlab))
}

// ---------------------------------------------------------------------------------------------
// Requests

/// The seconds a host asked to wait: `Retry-After`, or when its used-up limit starts again.
fn asked_wait(headers: &reqwest::header::HeaderMap) -> Option<Duration> {
    let number = |name: &str| headers.get(name)?.to_str().ok()?.trim().parse::<i64>().ok();
    let secs = number("retry-after").or_else(|| {
        let used_up = ["x-ratelimit-remaining", "ratelimit-remaining"]
            .iter()
            .any(|name| number(name) == Some(0));
        let reset = number("x-ratelimit-reset").or_else(|| number("ratelimit-reset"))?;
        used_up.then(|| reset - chrono::Utc::now().timestamp())
    })?;
    Some(Duration::from_secs(u64::try_from(secs).unwrap_or(0)))
}

async fn send(source: &ListSource, request: reqwest::RequestBuilder) -> Result<Value, Failure> {
    let name = source.provider.name();
    let response = crate::repo_list::authorize(request, &source.auth)
        .send()
        .await
        .map_err(|_| {
            Failure::new(
                "unreachable",
                format!("Noyce could not reach {name}. Check your internet connection."),
            )
        })?;
    let status = response.status().as_u16();
    let wait = asked_wait(response.headers());
    match status {
        200..=299 => response.json().await.map_err(|_| Failure::odd(name)),
        429 => Err(Failure::slow_down(name, wait)),
        403 if wait.is_some() => Err(Failure::slow_down(name, wait)),
        401 => Err(Failure::new(
            "sign_in",
            format!("{name} did not accept the saved sign-in. Sign in again in Settings."),
        )),
        403 => Err(Failure::new(
            "refused",
            format!(
                "{name} refused to list pull requests: the sign-in lacks access. Check it in Settings."
            ),
        )),
        404 => Err(Failure::new(
            "not_found",
            format!("{name} did not find what Noyce asked for."),
        )),
        _ => Err(Failure::new(
            "error",
            format!("{name} answered with an error ({status}). It is asked again later by itself."),
        )),
    }
}

async fn graphql(source: &ListSource, url: String, query: &str) -> Result<Value, Failure> {
    send(
        source,
        crate::repo_list::http()
            .post(url)
            .json(&json!({ "query": query })),
    )
    .await
}

// ---------------------------------------------------------------------------------------------
// Reading a reply

fn text(value: &Value, pointer: &str) -> String {
    value
        .pointer(pointer)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .chars()
        .filter(|c| !c.is_control())
        .take(300)
        .collect()
}

fn list<'a>(value: &'a Value, pointer: &str) -> &'a [Value] {
    value
        .pointer(pointer)
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

fn flag(value: &Value, pointer: &str) -> Option<bool> {
    value.pointer(pointer).and_then(Value::as_bool)
}

/// A web address a browser may open; anything else is dropped.
fn web(value: &Value, pointer: &str) -> String {
    let url = text(value, pointer);
    if url.starts_with("https://") || url.starts_with("http://") {
        url
    } else {
        String::new()
    }
}

/// A name that can stand inside a query as it is.
fn plain(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.' | '/' | '~' | '+'))
}

// ---------------------------------------------------------------------------------------------
// GitHub

const GITHUB_FIELDS: &str = "fragment F on PullRequest { number title url isDraft createdAt updatedAt mergeable reviewDecision headRefName baseRefName isCrossRepository repository { nameWithOwner } author { login } latestReviews(first: 10) { nodes { state } } reviewRequests(first: 10) { nodes { requestedReviewer { ... on User { login } } } } commits(last: 1) { nodes { commit { statusCheckRollup { state } } } } }";

fn github_query(repos: &[&String], first: bool) -> String {
    let mut query = format!(
        "{GITHUB_FIELDS} query {{ viewer {{ login }} rateLimit {{ cost remaining limit resetAt }}"
    );
    if first {
        // Yours and the ones waiting for you (or a team of yours) are listed whole, however many
        // newer ones their repository has.
        for (name, search) in [("mine", "author:@me"), ("review", "review-requested:@me")] {
            query.push_str(&format!(
                " {name}: search(query: \"is:pr is:open archived:false {search}\", type: ISSUE, first: 50) {{ nodes {{ ...F }} }}"
            ));
        }
    }
    for (at, repo) in repos.iter().enumerate() {
        let (owner, name) = repo.split_once('/').unwrap_or_default();
        query.push_str(&format!(
            " r{at}: repository(owner: \"{owner}\", name: \"{name}\") {{ nameWithOwner pullRequests(states: OPEN, first: {PER_REPO}, orderBy: {{field: UPDATED_AT, direction: DESC}}) {{ totalCount nodes {{ ...F }} }} }}"
        ));
    }
    query.push_str(" }");
    query
}

fn github_pr(node: &Value, viewer: &str, asked: bool) -> Option<Pr> {
    let is_viewer = |login: &str| !viewer.is_empty() && login.eq_ignore_ascii_case(viewer);
    let author = text(node, "/author/login");
    let reviews = |state: &str| {
        list(node, "/latestReviews/nodes")
            .iter()
            .any(|review| review["state"] == state)
    };
    let requests = list(node, "/reviewRequests/nodes");
    let review = match node["reviewDecision"].as_str() {
        Some("APPROVED") => "approved",
        Some("CHANGES_REQUESTED") => "changes_requested",
        Some(_) => "waiting",
        // The repository requires no review: say what was given.
        None if reviews("CHANGES_REQUESTED") => "changes_requested",
        None if reviews("APPROVED") => "approved",
        None if !requests.is_empty() => "waiting",
        None => "none",
    };
    Some(Pr {
        repo: text(node, "/repository/nameWithOwner"),
        number: node["number"].as_u64()?,
        title: text(node, "/title"),
        url: Some(web(node, "/url")).filter(|url| !url.is_empty())?,
        draft: flag(node, "/isDraft").unwrap_or(false),
        mine: is_viewer(&author),
        author,
        review_requested: asked
            || requests
                .iter()
                .any(|request| is_viewer(&text(request, "/requestedReviewer/login"))),
        created_at: text(node, "/createdAt"),
        updated_at: text(node, "/updatedAt"),
        checks: match node
            .pointer("/commits/nodes/0/commit/statusCheckRollup/state")
            .and_then(Value::as_str)
        {
            Some("SUCCESS") => "passing",
            Some("FAILURE" | "ERROR") => "failing",
            Some("PENDING" | "EXPECTED") => "running",
            Some(_) => "unknown",
            None => "none",
        },
        review,
        conflicts: match node["mergeable"].as_str() {
            Some("CONFLICTING") => Some(true),
            Some("MERGEABLE") => Some(false),
            _ => None,
        },
        source_branch: text(node, "/headRefName"),
        target_branch: text(node, "/baseRefName"),
        fork: flag(node, "/isCrossRepository").unwrap_or(false),
    })
}

/// A way to ask GitHub: over its API with a token, or through `gh` in a folder.
enum Way {
    Api(ListSource),
    Gh(PathBuf),
}

/// What `gh` said when it could not answer.
fn gh_failure(said: &str) -> Failure {
    let lower = said.to_ascii_lowercase();
    if lower.contains("rate limit") {
        Failure::slow_down("GitHub", None)
    } else if crate::tasks::is_auth_revoked(said) {
        Failure::new(
            "sign_in",
            "The GitHub CLI is not signed in. Run gh auth login, or sign in to GitHub in Settings."
                .to_owned(),
        )
    } else if lower.contains("error connecting") || lower.contains("dial tcp") {
        Failure::new(
            "unreachable",
            "Noyce could not reach GitHub. Check your internet connection.".to_owned(),
        )
    } else {
        Failure::new(
            "error",
            "The GitHub CLI could not list pull requests. It is asked again later by itself."
                .to_owned(),
        )
    }
}

async fn ask_github(way: &Way, query: &str) -> Result<Value, Failure> {
    let reply = match way {
        Way::Api(source) => {
            let url = format!("{}/graphql", source.api_base.trim_end_matches('/'));
            graphql(source, url, query).await?
        }
        Way::Gh(dir) => {
            let query = format!("query={query}");
            let out =
                crate::worktree_session::run("gh", dir, &["api", "graphql", "-f", query.as_str()])
                    .await
                    .map_err(|error| match error {
                        crate::worktree_session::WorktreeError::GitMissing => {
                            Failure::new("sign_in", crate::repo_list::missing(Provider::Github))
                        }
                        error => Failure::new("error", error.to_string()),
                    })?;
            // One repository it may not see makes `gh` fail, with the rest of the answer printed.
            serde_json::from_str::<Value>(&out.stdout)
                .ok()
                .filter(|reply| reply["data"].is_object())
                .ok_or_else(|| gh_failure(&format!("{}\n{}", out.stderr, out.stdout)))?
        }
    };
    let slow = list(&reply, "/errors")
        .iter()
        .any(|error| error["type"] == "RATE_LIMITED");
    if slow {
        return Err(Failure::slow_down("GitHub", None));
    }
    if !reply["data"].is_object() {
        return Err(Failure::odd("GitHub"));
    }
    Ok(reply)
}

/// Asks `first`, then the `gh` in WSL about the repositories the first way did not show.
async fn github(
    first: Result<ListSource, Failure>,
    wsl: &[PathBuf],
    repos: &BTreeSet<String>,
) -> Result<Read, Failure> {
    let mut read = Read {
        wait: MINUTE,
        ..Read::default()
    };
    let mut left: Vec<&String> = repos.iter().filter(|repo| plain(repo)).collect();
    let mut failure = None;
    let mut ways = Vec::new();
    match first {
        Ok(source) if source.auth == ApiAuth::Gh => {
            ways.push(Way::Gh(noyce_platform::user_home_dir()));
        }
        Ok(source) => ways.push(Way::Api(source)),
        Err(error) => failure = Some(error),
    }
    ways.extend(wsl.iter().cloned().map(Way::Gh));
    let mut answered = false;
    let mut points = 0_u32;
    'ways: for way in &ways {
        let mut unseen = Vec::new();
        let batches: Vec<_> = left.chunks(GITHUB_BATCH).enumerate().collect();
        let asking: Vec<_> = batches
            .iter()
            .map(|(at, batch)| {
                let query = github_query(batch, *at == 0);
                async move { ask_github(way, &query).await }
            })
            .collect();
        let mut replies = stream::iter(asking).buffered(AT_ONCE);
        for (at, batch) in batches {
            let Some(reply) = replies.next().await else {
                break;
            };
            let reply = match reply {
                Ok(reply) => reply,
                Err(error) => {
                    let stop = error.code == "rate_limited";
                    failure = failure.or(Some(error));
                    if stop {
                        break 'ways;
                    }
                    unseen.extend(&left[at * GITHUB_BATCH..]);
                    break;
                }
            };
            answered = true;
            let data = &reply["data"];
            let viewer = text(data, "/viewer/login");
            for (name, asked) in [("mine", false), ("review", true)] {
                for node in list(data, &format!("/{name}/nodes")) {
                    let known = text(node, "/repository/nameWithOwner").to_ascii_lowercase();
                    if repos.iter().any(|repo| repo.eq_ignore_ascii_case(&known)) {
                        github_pr(node, &viewer, asked)
                            .into_iter()
                            .for_each(|pr| read.add(pr));
                    }
                }
            }
            for (index, repo) in batch.iter().enumerate() {
                let Some(found) = data.get(format!("r{index}")).filter(|r| r.is_object()) else {
                    unseen.push(*repo);
                    continue;
                };
                let nodes = list(found, "/pullRequests/nodes");
                nodes
                    .iter()
                    .filter_map(|node| github_pr(node, &viewer, false))
                    .for_each(|pr| read.add(pr));
                let total = found
                    .pointer("/pullRequests/totalCount")
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                if total > nodes.len() as u64 {
                    read.more.push((text(found, "/nameWithOwner"), total));
                }
            }
            let limit = &data["rateLimit"];
            points += limit["cost"]
                .as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .unwrap_or(1);
            // The last tenth of the hour's limit is left to the agents and the person's own `gh`.
            if let (Some(remaining), Some(whole)) =
                (limit["remaining"].as_u64(), limit["limit"].as_u64())
                && remaining < whole / 10
                && let Ok(reset) = chrono::DateTime::parse_from_rfc3339(&text(limit, "/resetAt"))
            {
                let secs = (reset.to_utc() - chrono::Utc::now()).num_seconds();
                read.wait = read
                    .wait
                    .max(Duration::from_secs(u64::try_from(secs).unwrap_or(0)).min(LONGEST));
            }
        }
        left = unseen;
        if left.is_empty() {
            break;
        }
    }
    read.wait = read.wait.max(PER_GITHUB_POINT * points).min(LONGEST);
    // A limit reached half way is told, and what was listed before stays on the page.
    match failure {
        Some(error) if !answered || error.code == "rate_limited" => Err(error),
        _ => {
            read.unseen = left.into_iter().cloned().collect();
            Ok(read)
        }
    }
}

// ---------------------------------------------------------------------------------------------
// GitLab

const GITLAB_FIELDS: &str = "fragment F on MergeRequest { iid title webUrl draft createdAt updatedAt sourceBranch targetBranch conflicts approved sourceProjectId targetProjectId author { username } approvedBy(first: 5) { nodes { username } } reviewers(first: 10) { nodes { username mergeRequestInteraction { reviewState } } } headPipeline { status } project { fullPath } }";

fn gitlab_repos(repos: &[&String]) -> String {
    let mut query = format!("{GITLAB_FIELDS} {{ currentUser {{ username }}");
    for (at, repo) in repos.iter().enumerate() {
        query.push_str(&format!(
            " p{at}: project(fullPath: \"{repo}\") {{ fullPath mergeRequests(state: opened, first: {PER_REPO}, sort: UPDATED_DESC) {{ count nodes {{ ...F }} }} }}"
        ));
    }
    query.push_str(" }");
    query
}

fn gitlab_mine() -> String {
    format!(
        "{GITLAB_FIELDS} {{ currentUser {{ username mine: authoredMergeRequests(state: opened, first: {PER_REPO}, sort: UPDATED_DESC) {{ nodes {{ ...F }} }} review: reviewRequestedMergeRequests(state: opened, first: {PER_REPO}, sort: UPDATED_DESC) {{ nodes {{ ...F }} }} }} }}"
    )
}

fn gitlab_pr(node: &Value, viewer: &str) -> Option<Pr> {
    let is_viewer = |name: &str| !viewer.is_empty() && name.eq_ignore_ascii_case(viewer);
    let author = text(node, "/author/username");
    let reviewers = list(node, "/reviewers/nodes");
    let state = |reviewer: &Value| text(reviewer, "/mergeRequestInteraction/reviewState");
    let approvals = list(node, "/approvedBy/nodes");
    Some(Pr {
        repo: text(node, "/project/fullPath"),
        // GitLab writes the number as text.
        number: node["iid"].as_str()?.parse().ok()?,
        title: text(node, "/title"),
        url: Some(web(node, "/webUrl")).filter(|url| !url.is_empty())?,
        draft: flag(node, "/draft").unwrap_or(false),
        mine: is_viewer(&author),
        author,
        review_requested: reviewers.iter().any(|reviewer| {
            is_viewer(&text(reviewer, "/username"))
                && !matches!(state(reviewer).as_str(), "APPROVED" | "REQUESTED_CHANGES")
        }),
        created_at: text(node, "/createdAt"),
        updated_at: text(node, "/updatedAt"),
        checks: match node.pointer("/headPipeline/status").and_then(Value::as_str) {
            Some("SUCCESS") => "passing",
            Some("FAILED") => "failing",
            Some("CANCELED" | "CANCELING") => "stopped",
            Some("MANUAL" | "SCHEDULED") => "waiting",
            Some("SKIPPED") | None => "none",
            Some(_) => "running",
        },
        review: if reviewers
            .iter()
            .any(|reviewer| state(reviewer) == "REQUESTED_CHANGES")
        {
            "changes_requested"
        } else if flag(node, "/approved") == Some(true) && !approvals.is_empty() {
            "approved"
        } else if reviewers.is_empty() {
            "none"
        } else {
            "waiting"
        },
        conflicts: flag(node, "/conflicts"),
        source_branch: text(node, "/sourceBranch"),
        target_branch: text(node, "/targetBranch"),
        fork: node["sourceProjectId"] != node["targetProjectId"],
    })
}

async fn ask_gitlab(source: &ListSource, url: &str, query: &str) -> Result<Value, Failure> {
    let reply = graphql(source, url.to_owned(), query).await?;
    if reply["data"].is_object() {
        return Ok(reply);
    }
    // What GitLab says here is meant for whoever wrote the query.
    tracing::warn!(
        errors = list(&reply, "/errors").len(),
        "GitLab refused the merge request list"
    );
    Err(Failure::new(
        "error",
        "GitLab could not list merge requests for Noyce. An older GitLab server may not know this request."
            .to_owned(),
    ))
}

async fn gitlab(source: &ListSource, repos: &BTreeSet<String>) -> Result<Read, Failure> {
    let base = source.api_base.trim_end_matches('/');
    let url = format!("{}/graphql", base.strip_suffix("/v4").unwrap_or(base));
    let mut read = Read {
        wait: MINUTE,
        ..Read::default()
    };
    let known = |repo: &str| repos.iter().any(|it| it.eq_ignore_ascii_case(repo));
    let own = ask_gitlab(source, &url, &gitlab_mine()).await?;
    let viewer = text(&own, "/data/currentUser/username");
    if viewer.is_empty() {
        return Err(Failure::new(
            "sign_in",
            "GitLab did not accept the saved sign-in. Sign in again in Settings.".to_owned(),
        ));
    }
    for name in ["mine", "review"] {
        list(&own, &format!("/data/currentUser/{name}/nodes"))
            .iter()
            .filter_map(|node| gitlab_pr(node, &viewer))
            .filter(|pr| known(&pr.repo))
            .for_each(|pr| read.add(pr));
    }
    let asked: Vec<&String> = repos.iter().filter(|repo| plain(repo)).collect();
    let asking: Vec<_> = asked
        .chunks(GITLAB_BATCH)
        .map(|batch| {
            let (query, url) = (gitlab_repos(batch), url.as_str());
            async move { ask_gitlab(source, url, &query).await }
        })
        .collect();
    let mut replies = stream::iter(asking).buffered(AT_ONCE);
    for batch in asked.chunks(GITLAB_BATCH) {
        let Some(reply) = replies.next().await else {
            break;
        };
        let reply = reply?;
        for (at, repo) in batch.iter().enumerate() {
            let Some(found) = reply["data"]
                .get(format!("p{at}"))
                .filter(|p| p.is_object())
            else {
                read.unseen.push((*repo).clone());
                continue;
            };
            let nodes = list(found, "/mergeRequests/nodes");
            nodes
                .iter()
                .filter_map(|node| gitlab_pr(node, &viewer))
                .for_each(|pr| read.add(pr));
            let total = found
                .pointer("/mergeRequests/count")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            if total > nodes.len() as u64 {
                read.more.push((text(found, "/fullPath"), total));
            }
        }
    }
    Ok(read)
}

// ---------------------------------------------------------------------------------------------
// Bitbucket

fn bitbucket_pr(node: &Value, repo: &str, viewer: &str) -> Option<Pr> {
    let is_viewer = |user: &Value| !viewer.is_empty() && user["uuid"].as_str() == Some(viewer);
    let participants = list(node, "/participants");
    let said = |state: &str| participants.iter().any(|p| p["state"] == state);
    let reviewers = list(node, "/reviewers");
    let answered = participants
        .iter()
        .any(|p| is_viewer(&p["user"]) && p["state"].is_string());
    let author = match text(node, "/author/nickname") {
        name if name.is_empty() => text(node, "/author/display_name"),
        name => name,
    };
    Some(Pr {
        repo: repo.to_owned(),
        number: node["id"].as_u64()?,
        title: text(node, "/title"),
        url: Some(web(node, "/links/html/href")).filter(|url| !url.is_empty())?,
        draft: flag(node, "/draft").unwrap_or(false),
        author,
        mine: is_viewer(&node["author"]),
        review_requested: !answered && reviewers.iter().any(is_viewer),
        created_at: text(node, "/created_on"),
        updated_at: text(node, "/updated_on"),
        checks: "unknown",
        review: if said("changes_requested") {
            "changes_requested"
        } else if said("approved") {
            "approved"
        } else if reviewers.is_empty() {
            "none"
        } else {
            "waiting"
        },
        // Bitbucket's list does not say.
        conflicts: None,
        source_branch: text(node, "/source/branch/name"),
        target_branch: text(node, "/destination/branch/name"),
        fork: node.pointer("/source/repository/full_name")
            != node.pointer("/destination/repository/full_name"),
    })
}

fn bitbucket_checks(reply: &Value) -> &'static str {
    let states: Vec<&str> = list(reply, "/values")
        .iter()
        .filter_map(|status| status["state"].as_str())
        .collect();
    if states.is_empty() {
        "none"
    } else if states.contains(&"FAILED") {
        "failing"
    } else if states.contains(&"INPROGRESS") {
        "running"
    } else if states.contains(&"STOPPED") {
        "stopped"
    } else {
        "passing"
    }
}

async fn bitbucket_get(source: &ListSource, path: String) -> Result<Value, Failure> {
    let base = source.api_base.trim_end_matches('/');
    send(
        source,
        crate::repo_list::http().get(format!("{base}{path}")),
    )
    .await
}

async fn bitbucket(source: &ListSource, repos: &BTreeSet<String>) -> Result<Read, Failure> {
    let viewer = text(&bitbucket_get(source, "/user".to_owned()).await?, "/uuid");
    let mut read = Read::default();
    let asked: Vec<&String> = repos.iter().filter(|repo| plain(repo)).collect();
    let mut requests = 1 + asked.len();
    let lists: Vec<_> = asked
        .iter()
        .map(|repo| {
            bitbucket_get(source, format!(
                "/repositories/{repo}/pullrequests?state=OPEN&pagelen={PER_REPO}&sort=-updated_on&fields=%2Bvalues.participants,%2Bvalues.reviewers"
            ))
        })
        .collect();
    let replies: Vec<_> = stream::iter(lists).buffered(AT_ONCE).collect().await;
    for (repo, reply) in asked.into_iter().zip(replies) {
        let reply = match reply {
            Ok(reply) => reply,
            // One repository this sign-in may not see says nothing about the others.
            Err(error) if matches!(error.code, "not_found" | "refused") => {
                read.unseen.push(repo.clone());
                continue;
            }
            Err(error) => return Err(error),
        };
        let nodes = list(&reply, "/values");
        nodes
            .iter()
            .filter_map(|node| bitbucket_pr(node, repo, &viewer))
            .for_each(|pr| read.add(pr));
        let total = reply["size"].as_u64().unwrap_or(0);
        if total > nodes.len() as u64 {
            read.more.push((repo.clone(), total));
        }
    }
    // Yours and the ones waiting for you first, then the newest.
    read.prs.sort_by(|a, b| {
        (b.mine || b.review_requested)
            .cmp(&(a.mine || a.review_requested))
            .then_with(|| b.updated_at.cmp(&a.updated_at))
    });
    let paths: Vec<_> = read
        .prs
        .iter()
        .take(BITBUCKET_CHECKS)
        .map(|pr| {
            bitbucket_get(
                source,
                format!(
                    "/repositories/{}/pullrequests/{}/statuses?pagelen=50&fields=values.state",
                    pr.repo, pr.number
                ),
            )
        })
        .collect();
    requests += paths.len();
    let checks: Vec<_> = stream::iter(paths).buffered(AT_ONCE).collect().await;
    for (pr, reply) in read.prs.iter_mut().zip(checks) {
        if let Ok(reply) = reply {
            pr.checks = bitbucket_checks(&reply);
        }
    }
    let requests = u32::try_from(requests).unwrap_or(u32::MAX);
    read.wait = PER_BITBUCKET_REQUEST
        .saturating_mul(requests)
        .clamp(MINUTE, LONGEST);
    Ok(read)
}

#[cfg(test)]
mod tests;
