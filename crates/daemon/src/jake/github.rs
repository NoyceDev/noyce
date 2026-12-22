//! GitHub: the person's open issues, reviews asked of them, and the checks of their open pull
//! requests, all in one request; and the checks of their projects' default branches in another.

use super::watch::{Polled, WatchError, event, graphql, time};
use crate::automation::store;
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
      nodes { number title url repository { nameWithOwner } commits(last: 1) { nodes { commit { statusCheckRollup { state } } } } }
    }
  }
}"#;

/// Default branches asked about at a time.
const MOST_REPOS: usize = 50;

pub(super) async fn poll(
    db: &Arc<Mutex<Database>>,
    api: &str,
    settings: &JakeSettings,
) -> Result<Polled, WatchError> {
    let token = match current_token(DEFAULT_PROFILE_ID, Provider::Github) {
        Some(token) => token,
        None => crate::github_bot::gh_cli_token()
            .await
            .ok_or(WatchError::NotSignedIn)?,
    };
    let mut polled = ask(api, &token, settings).await?;
    if settings.sources.contains(&EventSource::Ci) {
        let projects = store(db, Database::list_projects)
            .await
            .map_err(|_| WatchError::Failed(None))?;
        let mut repos: Vec<String> = projects
            .iter()
            .filter_map(|it| it.canonical_key.strip_prefix("github.com/"))
            .map(str::to_owned)
            .collect();
        // Those the person set up for him first.
        let mapped = |repo: &String| {
            let is_it = |key: &str| key.eq_ignore_ascii_case(repo);
            settings.mappings.iter().any(|it| is_it(&it.key))
        };
        repos.sort_by_key(|repo| !mapped(repo));
        repos.truncate(MOST_REPOS);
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
    let branch = |(at, repo): (usize, &String)| branch(repo, &data[format!("r{at}")]);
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

fn branch(repo: &str, node: &Value) -> StateNow {
    let head = &node["defaultBranchRef"];
    let rollup = &head["target"]["statusCheckRollup"];
    // One the person cannot push to is not theirs to fix.
    let theirs = node["isArchived"] == false
        && matches!(
            node["viewerPermission"].as_str(),
            Some("ADMIN" | "MAINTAIN" | "WRITE")
        );
    let failed: Vec<&str> = nodes(&rollup["contexts"])
        .filter(|it| {
            let result = it["conclusion"].as_str().or(it["state"].as_str());
            matches!(
                result,
                Some("FAILURE" | "ERROR" | "TIMED_OUT" | "STARTUP_FAILURE")
            )
        })
        .filter_map(|it| it["name"].as_str().or(it["context"].as_str()))
        .collect();
    // A job that was only cancelled makes GitHub call the commit failed too.
    let broken = theirs && !failed.is_empty();
    let (state, kind) = match rollup["state"].as_str() {
        Some("FAILURE" | "ERROR") if broken => (Some("failed"), EventKind::Assigned),
        Some("SUCCESS") => (Some("passed"), EventKind::Unassigned),
        // Still running, cancelled, or no answer about it: as it was.
        _ => (None, EventKind::Unassigned),
    };
    let name = head["name"].as_str().unwrap_or_default();
    let mut event = event(
        EventSource::Ci,
        kind,
        &format!("{repo}@default"),
        &format!("Checks fail on {name}"),
        chrono::Utc::now(),
    );
    let commit = head["target"]["messageHeadline"]
        .as_str()
        .unwrap_or_default();
    event.payload_redacted = redact_chat_content(&format!(
        "The checks of the {name} branch fail. Find out why and fix the cause; do not switch a check off.\n\
         Failed: {}\nLatest commit: {commit}",
        failed.join(", ")
    ));
    event.repo = Some(repo.to_owned());
    event.url = node["url"].as_str().map(|url| format!("{url}/actions"));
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
        polled
            .states
            .extend(nodes(&data["viewer"]["pullRequests"]).filter_map(checks));
    }
    Ok(polled)
}

fn checks(node: &Value) -> Option<StateNow> {
    let rollup = &node["commits"]["nodes"][0]["commit"]["statusCheckRollup"]["state"];
    let (state, kind) = match rollup.as_str() {
        Some("FAILURE" | "ERROR") => (Some("failed"), EventKind::ChecksFailed),
        Some("SUCCESS") => (Some("passed"), EventKind::ChecksPassed),
        _ => (None, EventKind::ChecksPassed),
    };
    let mut event = item(EventSource::Ci, kind, node)?;
    // Checks run again do not change the pull request's own time.
    event.updated_at = chrono::Utc::now();
    Some(StateNow {
        key: format!("checks:{}", event.external_id),
        state,
        event,
    })
}

fn item(source: EventSource, kind: EventKind, node: &Value) -> Option<JakeEvent> {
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

pub(super) fn names(labels: &Value) -> Vec<String> {
    nodes(labels)
        .filter_map(|label| label["name"].as_str().map(str::to_owned))
        .collect()
}
