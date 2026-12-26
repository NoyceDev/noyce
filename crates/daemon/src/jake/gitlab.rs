//! GitLab, on gitlab.com or the person's own server: their open issues, merge requests that wait
//! for their review, and pipelines of their merge requests and projects' default branches.

use super::github::{default_branch, is_all, names, nodes};
use super::talks::{self, Talk};
use super::watch::{Polled, WatchError, event, graphql, projects_on, time};
use crate::connections::split_oauth;
use crate::forge::{self, DEFAULT_GITLAB_HOST};
use noyce_core::jake::{EventKind, EventSource, JakeEvent, JakeSettings, StateNow};
use noyce_core::profiles::DEFAULT_PROFILE_ID;
use noyce_core::redact::redact_chat_content;
use noyce_store::Database;
use serde_json::Value;
use std::fmt::Write as _;
use std::sync::Arc;
use tokio::sync::Mutex;

const MINE: &str = "query NoyceJake { currentUser { username
  reviewRequestedMergeRequests(state: opened, first: 50, sort: UPDATED_DESC) @include(if: TICKETS) { nodes { iid title webUrl updatedAt
    reviewers { nodes { username mergeRequestInteraction { reviewState } } } } }
  authoredMergeRequests(state: opened, first: 50, sort: UPDATED_DESC) @include(if: CHECKS) { pageInfo { hasNextPage } nodes { iid title webUrl updatedAt headPipeline { status } } }
} }";

pub(super) async fn poll(
    db: &Arc<Mutex<Database>>,
    api: &str,
    settings: &JakeSettings,
    talks: bool,
) -> Result<Polled, WatchError> {
    let saved =
        tokio::task::spawn_blocking(|| forge::load_gitlab_config_for_profile(DEFAULT_PROFILE_ID));
    let config = saved.await.ok().flatten();
    let config = config.ok_or(WatchError::NotSignedIn)?;
    let api = if forge::same_gitlab_server(&config.host, DEFAULT_GITLAB_HOST) {
        api.to_owned()
    } else {
        forge::api_base_for_host(&config.host)
    };
    let host = forge::host_from_api_base(&api);
    let repos = projects_on(db, &host, settings).await?;
    let mut polled = ask(&api, &config.token, settings, &repos).await?;
    if talks {
        polled.talks = talk(&api, &config.token).await.unwrap_or_default();
    }
    Ok(polled)
}

fn address(api: &str) -> String {
    let api = api.trim_end_matches('/').trim_end_matches("/v4");
    format!("{api}/graphql")
}

async fn talk(api: &str, token: &str) -> Result<Vec<Talk>, WatchError> {
    let (url, token) = (address(api), split_oauth(token).unwrap_or(token));
    let (me, _) = graphql(&url, token, "query NoyceJake { currentUser { username } }").await?;
    let me = me["currentUser"]["username"].as_str();
    talks::gitlab(&url, token, me.ok_or(WatchError::Failed(None))?).await
}

/// `repos` are the projects' paths on this server.
pub(super) async fn ask(
    api: &str,
    token: &str,
    settings: &JakeSettings,
    repos: &[String],
) -> Result<Polled, WatchError> {
    let token = split_oauth(token).unwrap_or(token);
    let url = address(api);
    let on = |source| settings.sources.contains(&source);
    let (tickets, checks) = (on(EventSource::Gitlab), on(EventSource::Ci));
    let word = |on| if on { "true" } else { "false" };
    let query = MINE
        .replace("TICKETS", word(tickets))
        .replace("CHECKS", word(checks));
    let (mine, whole) = graphql(&url, token, &query).await?;
    let me = &mine["currentUser"];
    let user = me["username"].as_str().ok_or(WatchError::Failed(None))?;
    let mut polled = Polled {
        partial: !whole,
        ..Polled::default()
    };
    // Who reviewed it stays one of its reviewers.
    let done = ["REVIEWED", "REQUESTED_CHANGES", "APPROVED"];
    let waits = |node: &&Value| {
        !nodes(&node["reviewers"]).any(|it| {
            let state = it["mergeRequestInteraction"]["reviewState"].as_str();
            it["username"] == me["username"] && state.is_some_and(|it| done.contains(&it))
        })
    };
    let reviews = nodes(&me["reviewRequestedMergeRequests"]).filter(waits);
    let reviews = reviews.filter_map(|node| {
        let event = item(EventSource::Gitlab, EventKind::ReviewRequested, '!', node)?;
        Some(StateNow {
            key: format!("review:{}", event.external_id),
            state: Some("asked"),
            event,
        })
    });
    polled.states.extend(reviews);
    let pipelines = nodes(&me["authoredMergeRequests"]).filter_map(|node| {
        let state = pipeline(&node["headPipeline"]["status"]);
        let kind = match state {
            Some("failed") => EventKind::ChecksFailed,
            _ => EventKind::ChecksPassed,
        };
        let mut event = item(EventSource::Ci, kind, '!', node)?;
        // A pipeline run again does not change the merge request's own time.
        event.updated_at = chrono::Utc::now();
        Some(StateNow {
            key: format!("checks:{}", event.external_id),
            state,
            event,
        })
    });
    polled.states.extend(pipelines);
    if checks && whole && is_all(&me["authoredMergeRequests"]) {
        polled.listed.push("checks:".to_owned());
    }

    let mut query = String::from("query NoyceJakeMore {");
    if tickets {
        let _ = write!(
            query,
            " issues(assigneeUsernames: [{}], state: opened, first: 100, sort: UPDATED_DESC) {{ count
              nodes {{ iid title description webUrl updatedAt labels {{ nodes {{ name: title }} }} }} }}",
            Value::from(user)
        );
    }
    let repos = if checks { repos } else { &[] };
    for (at, repo) in repos.iter().enumerate() {
        let _ = write!(
            query,
            " r{at}: project(fullPath: {}) {{ ...P }}",
            Value::from(repo.as_str())
        );
    }
    query.push_str(" }");
    if !repos.is_empty() {
        query.push_str(PROJECT);
    }
    if !tickets && repos.is_empty() {
        return Ok(polled);
    }
    let (data, whole) = graphql(&url, token, &query).await?;
    if tickets {
        let list = &data["issues"];
        let found: Vec<JakeEvent> = nodes(list)
            .filter_map(|node| {
                let mut ticket = item(EventSource::Gitlab, EventKind::Assigned, '#', node)?;
                ticket.payload_redacted =
                    redact_chat_content(node["description"].as_str().unwrap_or_default());
                ticket.labels = names(&node["labels"]);
                Some(ticket)
            })
            .collect();
        let all = whole && list["count"].as_u64() == Some(found.len() as u64);
        polled.tickets = Some((found, all));
    }
    let branches = (0..repos.len()).filter_map(|at| branch(&data[format!("r{at}")]));
    polled.states.extend(branches);
    polled.partial |= !whole;
    Ok(polled)
}

const PROJECT: &str = " fragment P on Project {
  archived webUrl userPermissions { pushCode }
  repository { rootRef tree { lastCommit { title pipelines(first: 1) { nodes {
    status jobs(statuses: [FAILED], first: 50) { nodes { name allowFailure } }
  } } } } }
}";

/// How a pipeline ended. `None` while it runs, was cancelled or is not there.
fn pipeline(status: &Value) -> Option<&'static str> {
    match status.as_str() {
        Some("FAILED") => Some("failed"),
        Some("SUCCESS") => Some("passed"),
        _ => None,
    }
}

fn branch(node: &Value) -> Option<StateNow> {
    let url = node["webUrl"].as_str()?;
    let commit = &node["repository"]["tree"]["lastCommit"];
    let last = &commit["pipelines"]["nodes"][0];
    // One the person cannot push to is not theirs to fix.
    let theirs = node["archived"] == false && node["userPermissions"]["pushCode"] == true;
    let state = pipeline(&last["status"]).filter(|it| theirs || *it == "passed");
    let failed: Vec<&str> = nodes(&last["jobs"])
        .filter(|job| job["allowFailure"] != true)
        .filter_map(|job| job["name"].as_str())
        .collect();
    Some(default_branch(
        &place(url),
        node["repository"]["rootRef"].as_str().unwrap_or_default(),
        state,
        &failed,
        commit["title"].as_str().unwrap_or_default(),
        Some(format!("{url}/-/pipelines")),
    ))
}

/// The project a page is of, as Noyce names it: `gitlab.com/group/app`.
pub(super) fn place(url: &str) -> String {
    let address = url.split_once("://").map_or(url, |it| it.1);
    let project = address.split("/-/").next().unwrap_or(address);
    project.trim_end_matches('/').to_owned()
}

/// `mark` is what GitLab writes before the number: `#` for an issue, `!` for a merge request.
pub(super) fn item(
    source: EventSource,
    kind: EventKind,
    mark: char,
    node: &Value,
) -> Option<JakeEvent> {
    let url = node["webUrl"].as_str()?;
    let repo = place(url);
    let id = format!("{}{mark}{}", repo.split_once('/')?.1, node["iid"].as_str()?);
    let title = node["title"].as_str().unwrap_or_default();
    let mut event = event(source, kind, &id, title, time(&node["updatedAt"]));
    event.repo = Some(repo);
    event.url = Some(url.to_owned());
    Some(event)
}
