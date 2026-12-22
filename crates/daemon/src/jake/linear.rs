//! Linear: the person's open issues.

use super::github::{names, nodes};
use super::watch::{Polled, WatchError, event, graphql, time};
use crate::connections::{Provider, current_token};
use noyce_core::jake::{EventKind, EventSource};
use noyce_core::profiles::DEFAULT_PROFILE_ID;
use noyce_core::redact::redact_chat_content;

const QUERY: &str = r#"query NoyceJake {
  issues(first: 100, orderBy: updatedAt, filter: { assignee: { isMe: { eq: true } }, state: { type: { nin: ["completed", "canceled"] } } }) {
    nodes { identifier title description url updatedAt team { key } labels(first: 10) { nodes { name } } }
    pageInfo { hasNextPage }
  }
}"#;

pub(super) async fn poll(api: &str) -> Result<Polled, WatchError> {
    let token =
        current_token(DEFAULT_PROFILE_ID, Provider::Linear).ok_or(WatchError::NotSignedIn)?;
    ask(api, &token).await
}

pub(super) async fn ask(api: &str, token: &str) -> Result<Polled, WatchError> {
    let url = format!("{}/graphql", api.trim_end_matches('/'));
    let (data, whole) = graphql(&url, token, QUERY).await?;
    let issues = &data["issues"];
    let tickets = nodes(issues)
        .filter_map(|node| {
            let title = node["title"].as_str().unwrap_or_default();
            let mut ticket = event(
                EventSource::Linear,
                EventKind::Assigned,
                node["identifier"].as_str()?,
                title,
                time(&node["updatedAt"]),
            );
            ticket.project_key = node["team"]["key"].as_str().map(str::to_owned);
            ticket.url = node["url"].as_str().map(str::to_owned);
            ticket.labels = names(&node["labels"]);
            ticket.payload_redacted =
                redact_chat_content(node["description"].as_str().unwrap_or_default());
            Some(ticket)
        })
        .collect();
    let all = whole && issues["pageInfo"]["hasNextPage"] == false;
    Ok(Polled {
        tickets: Some((tickets, all)),
        states: Vec::new(),
        partial: false,
    })
}
