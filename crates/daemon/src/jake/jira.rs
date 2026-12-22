//! Jira: the person's open issues.

use super::watch::{Polled, WatchError, event};
use crate::jira::JiraClient;
use noyce_core::jake::{EventKind, EventSource};
use noyce_core::profiles::DEFAULT_PROFILE_ID;
use noyce_core::redact::redact_chat_content;
use noyce_store::Database;
use std::sync::Arc;
use tokio::sync::Mutex;

const JQL: &str = "assignee = currentUser() AND statusCategory != Done ORDER BY updated DESC";
const MOST: u32 = 100;

pub(super) async fn poll(db: &Arc<Mutex<Database>>) -> Result<Polled, WatchError> {
    let client = JiraClient::from_saved_for_profile(&*db.lock().await, DEFAULT_PROFILE_ID, "")
        .map_err(|_| WatchError::NotSignedIn)?
        .0;
    ask(&client).await
}

pub(super) async fn ask(client: &JiraClient) -> Result<Polled, WatchError> {
    let issues = client
        .search_issues(JQL, MOST)
        .await
        .map_err(|_| WatchError::Failed(None))?;
    let all = issues.len() < MOST as usize;
    let tickets = issues
        .into_iter()
        .map(|issue| {
            // Jira writes the offset without a colon.
            let updated = issue
                .updated
                .as_deref()
                .and_then(|at| chrono::DateTime::parse_from_str(at, "%Y-%m-%dT%H:%M:%S%.f%z").ok())
                .map_or_else(chrono::Utc::now, |at| at.to_utc());
            let mut ticket = event(
                EventSource::Jira,
                EventKind::Assigned,
                &issue.key,
                &issue.summary,
                updated,
            );
            ticket.project_key = Some(issue.project_key);
            ticket.url = Some(issue.url);
            ticket.labels = issue.labels;
            ticket.payload_redacted = redact_chat_content(&issue.description);
            ticket
        })
        .collect();
    Ok(Polled {
        tickets: Some((tickets, all)),
        states: Vec::new(),
        partial: false,
    })
}
