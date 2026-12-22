//! Jira: the person's open issues.

use super::talks;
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

/// Issues with a conversation the person may be part of.
const TALKS: &str = "(assignee = currentUser() OR reporter = currentUser() OR watcher = currentUser()) AND statusCategory != Done AND updated >= -14d ORDER BY updated DESC";

pub(super) async fn poll(db: &Arc<Mutex<Database>>, talks: bool) -> Result<Polled, WatchError> {
    let client = JiraClient::from_saved_for_profile(&*db.lock().await, DEFAULT_PROFILE_ID, "")
        .map_err(|_| WatchError::NotSignedIn)?
        .0;
    let mut polled = ask(&client).await?;
    if talks && let Ok(me) = client.test_connection().await {
        let found = client.search(TALKS, 40, &["summary", "comment"]).await;
        polled.talks = talks::jira(&found.unwrap_or_default(), &me.account_id);
    }
    Ok(polled)
}

/// Jira writes the offset without a colon.
pub(super) fn time(at: Option<&str>) -> Option<chrono::DateTime<chrono::Utc>> {
    let at = chrono::DateTime::parse_from_str(at?, "%Y-%m-%dT%H:%M:%S%.f%z").ok()?;
    Some(at.to_utc())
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
            let updated = time(issue.updated.as_deref()).unwrap_or_else(chrono::Utc::now);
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
        ..Polled::default()
    })
}
