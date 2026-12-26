//! GitHub: the person's open issues, reviews asked of them, and the checks of their open pull
//! requests, all in one request; and the checks of their projects' default branches in another.

use super::talks;
use super::watch::{Polled, WatchError, event, graphql, projects_on, time};
use crate::connections::{Provider, current_token};
use noyce_core::jake::{EventKind, EventSource, JakeEvent, JakeSettings, StateNow};
use noyce_core::profiles::DEFAULT_PROFILE_ID;
use noyce_core::redact::redact_chat_content;
use noyce_store::Database;
use serde_json::Value;
use std::sync::Arc;
use tokio::sync::Mutex;

const QUERY: &str = r#"query NoyceJake {
  issues: search(type: ISSUE, first: 100, query: "is:open is:issue assignee:@me archived:false sort:updated-desc") @include(if: TICKETS) {
    issueCount
    nodes { ... on Issue { number title body url updatedAt repository { nameWithOwner } labels(first: 20) { nodes { name } } } }
  }
  reviews: search(type: ISSUE, first: 50, query: "is:open is:pr review-requested:@me archived:false sort:updated-desc") @include(if: TICKETS) {
    nodes { ... on PullRequest { number title url updatedAt repository { nameWithOwner } } }
  }
  viewer @include(if: CHECKS) {
    pullRequests(states: OPEN, first: 50, orderBy: { field: UPDATED_AT, direction: DESC }) {
      pageInfo { hasNextPage }
      nodes { number title url repository { nameWithOwner } commits(last: 1) { nodes { commit { statusCheckRollup { state
        contexts(first: 100) { nodes {
          ... on CheckRun { name conclusion } ... on StatusContext { context state }
        } } } } } } }
    }
  }
}"#;

pub(super) async fn poll(
    db: &Arc<Mutex<Database>>,
    api: &str,
    settings: &JakeSettings,
    talks: bool,
) -> Result<Polled, WatchError> {
    let token = match current_token(DEFAULT_PROFILE_ID, Provider::Github) {
        Some(token) => token,
        None => crate::github_bot::gh_cli_token()
            .await
            .ok_or(WatchError::NotSignedIn)?,
    };
    let mut polled = ask(api, &token, settings).await?;
    if talks {
        let url = format!("{}/graphql", api.trim_end_matches('/'));
        polled.talks = talks::github(&url, &token).await.unwrap_or_default();
    }
    if settings.sources.contains(&EventSource::Ci) {
        let repos = projects_on(db, "github.com", settings).await?;
        polled.states.extend(branches(api, &token, &repos).await?);
    }
    Ok(polled)
}

/// The checks of each repository's default branch. A broken one is a ticket of its own, which
/// goes away when the checks pass again.
pub(super) async fn branches(
    api: &str,
    token: &str,
    repos: &[String],
) -> Result<Vec<StateNow>, WatchError> {
    use std::fmt::Write as _;
    if repos.is_empty() {
        return Ok(Vec::new());
    }
    let mut query = String::from("query NoyceJakeBranches {");
    for (at, repo) in repos.iter().enumerate() {
        let (owner, name) = repo.split_once('/').unwrap_or((repo, ""));
        let (owner, name) = (Value::from(owner), Value::from(name));
        let _ = write!(
            query,
            " r{at}: repository(owner: {owner}, name: {name}) {{ ...R }}"
        );
    }
    query.push_str(BRANCH);
    let url = format!("{}/graphql", api.trim_end_matches('/'));
    let (data, _) = graphql(&url, token, &query).await?;
    // GitHub answers for a repository under its earlier names too. That is one ticket.
    let real = |at: usize| {
        let url = data[format!("r{at}")]["url"].as_str()?;
        let mut parts = url.trim_end_matches('/').rsplitn(3, '/');
        let (name, owner) = (parts.next()?, parts.next()?);
        Some(format!("{owner}/{name}").to_lowercase())
    };
    let own = |at: usize| real(at).is_none_or(|it| it == repos[at].to_lowercase());
    let again = |at: usize| {
        !own(at) && (0..repos.len()).any(|it| real(it) == real(at) && (own(it) || it < at))
    };
    let branch = |(at, repo): (usize, &String)| {
        let mut now = branch(repo, &data[format!("r{at}")]);
        if again(at) {
            now.state = Some("passed");
            now.event.kind = EventKind::Unassigned;
        }
        now
    };
    Ok(repos.iter().enumerate().map(branch).collect())
}

const BRANCH: &str = r" } fragment R on Repository {
  isArchived viewerPermission url
  defaultBranchRef { name target { ... on Commit { messageHeadline statusCheckRollup { state
    contexts(first: 100) { nodes {
      ... on CheckRun { name conclusion } ... on StatusContext { context state }
    } }
  } } } }
}";

/// The names of the checks that failed.
fn failed(rollup: &Value) -> Vec<&str> {
    nodes(&rollup["contexts"])
        .filter(|it| {
            let result = it["conclusion"].as_str().or(it["state"].as_str());
            matches!(
                result,
                Some("FAILURE" | "ERROR" | "TIMED_OUT" | "STARTUP_FAILURE")
            )
        })
        .filter_map(|it| it["name"].as_str().or(it["context"].as_str()))
        .collect()
}

fn branch(repo: &str, node: &Value) -> StateNow {
    let head = &node["defaultBranchRef"];
    let rollup = &head["target"]["statusCheckRollup"];
    // One the person cannot push to is not theirs to fix.
    let theirs = node["isArchived"] == false
        && matches!(
            node["viewerPermission"].as_str(),
            Some("ADMIN" | "MAINTAIN" | "WRITE")
        );
    let failed = failed(rollup);
    // A job that was only cancelled makes GitHub call the commit failed too.
    let broken = theirs && !failed.is_empty();
    let state = match rollup["state"].as_str() {
        Some("FAILURE" | "ERROR") if broken => Some("failed"),
        Some("SUCCESS") => Some("passed"),
        // Still running, cancelled, or no answer about it: as it was.
        _ => None,
    };
    let url = node["url"].as_str().map(|url| format!("{url}/actions"));
    default_branch(
        repo,
        head["name"].as_str().unwrap_or_default(),
        state,
        &failed,
        head["target"]["messageHeadline"]
            .as_str()
            .unwrap_or_default(),
        url,
    )
}

/// The checks of a default branch: when they fail that is a ticket, which goes away when they
/// pass again.
pub(super) fn default_branch(
    repo: &str,
    name: &str,
    state: Option<&'static str>,
    failed: &[&str],
    commit: &str,
    url: Option<String>,
) -> StateNow {
    let kind = match state {
        Some("failed") => EventKind::Assigned,
        _ => EventKind::Unassigned,
    };
    let short = repo.rsplit('/').next().unwrap_or(repo);
    let title = format!("Checks fail on {name} in {short}");
    let id = format!("{repo}@default");
    let mut event = event(EventSource::Ci, kind, &id, &title, chrono::Utc::now());
    event.payload_redacted = redact_chat_content(&format!(
        "The checks of the {name} branch fail. Find out why and fix the cause; do not switch a check off.\n\
         Failed: {}\nLatest commit: {commit}",
        failed.join(", ")
    ));
    event.repo = Some(repo.to_owned());
    event.url = url;
    StateNow {
        key: format!("branch:{repo}"),
        state,
        event,
    }
}

pub(super) async fn ask(
    api: &str,
    token: &str,
    settings: &JakeSettings,
) -> Result<Polled, WatchError> {
    let url = format!("{}/graphql", api.trim_end_matches('/'));
    let on = |source| settings.sources.contains(&source);
    let word = |source| if on(source) { "true" } else { "false" };
    // Only what the person asked him to watch.
    let query = QUERY
        .replace("TICKETS", word(EventSource::Github))
        .replace("CHECKS", word(EventSource::Ci));
    let (data, whole) = graphql(&url, token, &query).await?;
    let mut polled = Polled {
        partial: !whole,
        ..Polled::default()
    };
    if on(EventSource::Github) {
        let issues = &data["issues"];
        let tickets: Vec<JakeEvent> = nodes(issues)
            .filter_map(|node| {
                let mut ticket = item(EventSource::Github, EventKind::Assigned, node)?;
                ticket.payload_redacted =
                    redact_chat_content(node["body"].as_str().unwrap_or_default());
                ticket.labels = names(&node["labels"]);
                Some(ticket)
            })
            .collect();
        let all = whole && issues["issueCount"].as_u64() == Some(tickets.len() as u64);
        polled.tickets = Some((tickets, all));
        polled
            .states
            .extend(nodes(&data["reviews"]).filter_map(|node| {
                let event = item(EventSource::Github, EventKind::ReviewRequested, node)?;
                Some(StateNow {
                    key: format!("review:{}", event.external_id),
                    state: Some("asked"),
                    event,
                })
            }));
    }
    if on(EventSource::Ci) {
        let pulls = &data["viewer"]["pullRequests"];
        polled.states.extend(nodes(pulls).filter_map(checks));
        if whole && is_all(pulls) {
            polled.listed.push("checks:".to_owned());
        }
    }
    Ok(polled)
}

fn checks(node: &Value) -> Option<StateNow> {
    let rollup = &node["commits"]["nodes"][0]["commit"]["statusCheckRollup"];
    let failed = failed(rollup);
    // Only cancelled, there is nothing to fix.
    let broken = !failed.is_empty() || rollup["contexts"].is_null();
    let (state, kind) = match rollup["state"].as_str() {
        Some("FAILURE" | "ERROR") if broken => (Some("failed"), EventKind::ChecksFailed),
        Some("SUCCESS") => (Some("passed"), EventKind::ChecksPassed),
        _ => (None, EventKind::ChecksPassed),
    };
    let mut event = item(EventSource::Ci, kind, node)?;
    if !failed.is_empty() {
        event.payload_redacted = redact_chat_content(&format!("Failed: {}", failed.join(", ")));
    }
    // Checks run again do not change the pull request's own time.
    event.updated_at = chrono::Utc::now();
    Some(StateNow {
        key: format!("checks:{}", event.external_id),
        state,
        event,
    })
}

pub(super) fn item(source: EventSource, kind: EventKind, node: &Value) -> Option<JakeEvent> {
    let repo = node["repository"]["nameWithOwner"].as_str()?;
    let id = format!("{repo}#{}", node["number"].as_u64()?);
    let title = node["title"].as_str().unwrap_or_default();
    let mut event = event(source, kind, &id, title, time(&node["updatedAt"]));
    event.repo = Some(repo.to_owned());
    event.url = node["url"].as_str().map(str::to_owned);
    Some(event)
}

pub(super) fn nodes(list: &Value) -> impl Iterator<Item = &Value> {
    list["nodes"].as_array().into_iter().flatten()
}

/// Whether a list is there and has no further page.
pub(super) fn is_all(list: &Value) -> bool {
    list["nodes"].is_array() && list["pageInfo"]["hasNextPage"] == false
}

pub(super) fn names(labels: &Value) -> Vec<String> {
    nodes(labels)
        .filter_map(|label| label["name"].as_str().map(str::to_owned))
        .collect()
}
