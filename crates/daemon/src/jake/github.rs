//! GitHub: the person's open issues, reviews asked of them, and the checks of their open pull
//! requests, all in one request.

use super::watch::{Polled, WatchError, event, graphql, time};
use crate::connections::{Provider, current_token};
use noyce_core::jake::{EventKind, EventSource, JakeEvent, JakeSettings, StateNow};
use noyce_core::profiles::DEFAULT_PROFILE_ID;
use noyce_core::redact::redact_chat_content;
use serde_json::Value;

const QUERY: &str = r#"query NoyceJake {
  issues: search(type: ISSUE, first: 50, query: "is:open is:issue assignee:@me archived:false sort:updated-desc") {
    issueCount
    nodes { ... on Issue { number title body url updatedAt repository { nameWithOwner } labels(first: 20) { nodes { name } } } }
  }
  reviews: search(type: ISSUE, first: 50, query: "is:open is:pr review-requested:@me archived:false sort:updated-desc") {
    nodes { ... on PullRequest { number title url updatedAt repository { nameWithOwner } } }
  }
  viewer {
    pullRequests(states: OPEN, first: 50, orderBy: { field: UPDATED_AT, direction: DESC }) {
      nodes { number title url repository { nameWithOwner } commits(last: 1) { nodes { commit { statusCheckRollup { state } } } } }
    }
  }
}"#;

pub(super) async fn poll(api: &str, settings: &JakeSettings) -> Result<Polled, WatchError> {
    let token = match current_token(DEFAULT_PROFILE_ID, Provider::Github) {
        Some(token) => token,
        None => crate::github_bot::gh_cli_token()
            .await
            .ok_or(WatchError::NotSignedIn)?,
    };
    ask(api, &token, settings).await
}

pub(super) async fn ask(
    api: &str,
    token: &str,
    settings: &JakeSettings,
) -> Result<Polled, WatchError> {
    let url = format!("{}/graphql", api.trim_end_matches('/'));
    let (data, whole) = graphql(&url, token, QUERY).await?;
    let on = |source| settings.sources.contains(&source);
    let mut polled = Polled::default();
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
    let event = item(EventSource::Ci, kind, node)?;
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
