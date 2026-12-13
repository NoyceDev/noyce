//! Linear intake for bots, by polling the GraphQL API with the owner's API key.
//!
//! Requests: new comments in watched teams that mention the key's account or contain the bot's
//! phrase, and issues newly assigned to that account. Replies are comments on the issue.

use crate::bot_inbound::{Creds, Endpoints, Inbound};
use crate::bots::{BotConnector, BotOrigin, ConnectorKind};
use noyce_core::profiles::DEFAULT_PROFILE_ID;
use noyce_store::Database;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::Mutex;

/// Signature on every comment the bot posts; comments carrying it are never treated as requests.
pub(crate) const SIGNATURE: &str = "_Sent by the Noyce bot_";
const CURSOR_KEY: &str = "bot_linear_cursor";

const POLL_QUERY: &str = r"query NoyceBotPoll($since: DateTimeOrDuration!) {
  viewer { id name displayName email }
  comments(first: 50, orderBy: createdAt, filter: { createdAt: { gt: $since } }) {
    nodes { id body createdAt user { id name displayName email } issue { id identifier title team { key } } }
  }
  issues(first: 50, orderBy: updatedAt, filter: { assignee: { isMe: { eq: true } }, updatedAt: { gt: $since } }) {
    nodes {
      id identifier title description team { key }
      history(first: 10) { nodes { createdAt actor { id name displayName email } toAssignee { id } } }
    }
  }
}";

async fn graphql(
    client: &reqwest::Client,
    api: &str,
    key: &str,
    query: &str,
    variables: Value,
) -> Result<Value, String> {
    let key = key.trim();
    let auth = if key.starts_with("lin_oauth") {
        format!("Bearer {key}")
    } else {
        key.to_owned()
    };
    let response = client
        .post(api)
        .header("authorization", auth)
        .json(&json!({"query": query, "variables": variables}))
        .send()
        .await
        .map_err(|_| "Linear could not be reached.|Check this computer's internet connection. Noyce retries on its own.".to_owned())?;
    let status = response.status();
    if status == reqwest::StatusCode::UNAUTHORIZED || status == reqwest::StatusCode::FORBIDDEN {
        return Err("Linear rejected the API key.|Create a new personal API key in Linear, Settings, Security and access, and paste it in the bot's setup.".into());
    }
    let body: Value = response.json().await.map_err(|_| {
        "Linear sent an unexpected answer.|Noyce retries on the next check.".to_owned()
    })?;
    if let Some(error) = body["errors"].as_array().and_then(|errors| errors.first()) {
        let message = error["message"].as_str().unwrap_or("unknown error");
        return Err(format!(
            "Linear returned an error: {message}.|Choose Test in the bot's setup. If it keeps failing, create a new API key."
        ));
    }
    if !status.is_success() {
        return Err(format!(
            "Linear returned an error ({status}).|Noyce retries on the next check."
        ));
    }
    Ok(body["data"].clone())
}

/// Posts a comment on the issue and returns its ID.
pub(crate) async fn post_comment(
    client: &reqwest::Client,
    api: &str,
    key: &str,
    issue_id: &str,
    text: &str,
) -> Result<String, String> {
    let data = graphql(
        client,
        api,
        key,
        "mutation NoyceBotReply($issueId: String!, $body: String!) { commentCreate(input: { issueId: $issueId, body: $body }) { success comment { id } } }",
        json!({"issueId": issue_id, "body": format!("{text}\n\n{SIGNATURE}")}),
    )
    .await
    .map_err(|error| error.split('|').next().unwrap_or_default().to_owned() + " The API key needs write access to comment.")?;
    if data["commentCreate"]["success"] != true {
        return Err("Linear did not accept the comment. The API key needs write access.".into());
    }
    Ok(data["commentCreate"]["comment"]["id"]
        .as_str()
        .unwrap_or_default()
        .to_owned())
}

/// Replaces the text of a comment the bot posted.
pub(crate) async fn update_comment(
    client: &reqwest::Client,
    api: &str,
    key: &str,
    comment_id: &str,
    text: &str,
) -> Result<(), String> {
    let data = graphql(
        client,
        api,
        key,
        "mutation NoyceBotEdit($id: String!, $body: String!) { commentUpdate(id: $id, input: { body: $body }) { success } }",
        json!({"id": comment_id, "body": format!("{text}\n\n{SIGNATURE}")}),
    )
    .await
    .map_err(|error| error.split('|').next().unwrap_or_default().to_owned() + " The API key needs write access to comment.")?;
    if data["commentUpdate"]["success"] != true {
        return Err("Linear did not accept the edit. The API key needs write access.".into());
    }
    Ok(())
}

/// Removes the phrase that asked the bot; `None` when the comment does not ask it.
pub(crate) fn asks_bot(body: &str, viewer: &Value, phrase: &str) -> Option<String> {
    let lower = body.to_lowercase();
    let mut needles: Vec<String> = Vec::new();
    if !phrase.trim().is_empty() {
        needles.push(phrase.trim().to_lowercase());
    }
    for field in ["displayName", "name"] {
        if let Some(name) = viewer[field].as_str().filter(|n| !n.is_empty()) {
            needles.push(format!("@{}", name.to_lowercase()));
            // Linear stores mentions as profile links in comment Markdown.
            needles.push(format!("/profiles/{})", name.to_lowercase()));
        }
    }
    let (at, len) = needles
        .iter()
        .find_map(|needle| lower.find(needle.as_str()).map(|at| (at, needle.len())))?;
    // Drop the whole mention, including a Markdown link around a profile URL.
    let mut start = body[..at]
        .rfind('[')
        .filter(|open| !body[*open..at].contains(' '))
        .unwrap_or(at);
    let mut end = at + len;
    if start < at || body[..at].ends_with('[') {
        start = start.min(at.saturating_sub(1));
        // `[@name](https://linear.app/org/profiles/name)`: skip to the link's closing parenthesis.
        if let Some(close) = body[end..]
            .find(')')
            .filter(|close| !body[end..end + close].contains(' '))
        {
            end += close + 1;
        }
    }
    let cleaned = format!("{}{}", &body[..start], &body[end..]);
    let cleaned = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    Some(if cleaned.is_empty() {
        "(asked without a question)".into()
    } else {
        cleaned
    })
}

fn load_cursors(db: &Database, profile_id: &str) -> HashMap<String, String> {
    db.get_profile_pref(profile_id, CURSOR_KEY)
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

fn save_cursor(db: &Database, profile_id: &str, at: &str) -> Result<(), String> {
    let mut cursors = load_cursors(db, profile_id);
    cursors.insert("all".into(), at.to_owned());
    let raw = serde_json::to_string(&cursors).map_err(|e| e.to_string())?;
    db.set_profile_pref(profile_id, CURSOR_KEY, &raw)
        .map_err(|e| e.to_string())
}

fn watched(configs: &[&BotConnector], team: &str) -> bool {
    configs.iter().any(|config| {
        config
            .authorized_targets
            .iter()
            .any(|key| key.trim().eq_ignore_ascii_case(team))
    })
}

fn person(user: &Value) -> (String, String, Option<String>) {
    let id = user["id"].as_str().unwrap_or_default().to_owned();
    let name = user["displayName"]
        .as_str()
        .filter(|n| !n.is_empty())
        .or_else(|| user["name"].as_str())
        .unwrap_or_default();
    (
        id,
        format!("@{name}"),
        user["email"].as_str().map(str::to_owned),
    )
}

/// Checks Linear once for new requests in the watched teams for the default profile.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) async fn poll(
    db: &Arc<Mutex<Database>>,
    endpoints: &Endpoints,
    creds: &Creds,
    configs: &[&BotConnector],
    key: &str,
) -> Result<(), String> {
    poll_for_profile(db, endpoints, creds, DEFAULT_PROFILE_ID, configs, key).await
}

/// Checks Linear once for new requests in the watched teams scoped to `profile_id`.
pub(crate) async fn poll_for_profile(
    db: &Arc<Mutex<Database>>,
    endpoints: &Endpoints,
    creds: &Creds,
    profile_id: &str,
    configs: &[&BotConnector],
    key: &str,
) -> Result<(), String> {
    let started = chrono::Utc::now();
    let since = load_cursors(&*db.lock().await, profile_id)
        .get("all")
        .cloned();
    let Some(since) = since else {
        // First check: start from now, never from old history.
        return save_cursor(&*db.lock().await, profile_id, &started.to_rfc3339());
    };
    let client = crate::bot_inbound::http();
    let data = graphql(
        &client,
        &endpoints.linear_api,
        key,
        POLL_QUERY,
        json!({"since": since}),
    )
    .await?;
    let viewer = &data["viewer"];
    let viewer_id = viewer["id"].as_str().unwrap_or_default();
    let mut found: Vec<(Inbound, Option<String>)> = Vec::new();
    for comment in data["comments"]["nodes"].as_array().into_iter().flatten() {
        let issue = &comment["issue"];
        let team = issue["team"]["key"].as_str().unwrap_or_default();
        let body = comment["body"].as_str().unwrap_or_default();
        if !watched(configs, team) || body.contains(SIGNATURE) {
            continue;
        }
        // A bot's own phrase picks that bot; a mention of the account reaches them all.
        let by_phrase = configs
            .iter()
            .filter(|config| watched(&[config], team) && !config.trigger.trim().is_empty())
            .find_map(|config| {
                asks_bot(body, &Value::Null, &config.trigger)
                    .map(|text| (text, Some(config.bot_id())))
            });
        let Some((text, bot_hint)) =
            by_phrase.or_else(|| asks_bot(body, viewer, "").map(|text| (text, None)))
        else {
            continue;
        };
        let (user_id, user_name, email) = person(&comment["user"]);
        let identifier = issue["identifier"].as_str().unwrap_or_default();
        found.push((
            Inbound {
                kind: ConnectorKind::Linear,
                event_id: format!(
                    "linear:comment:{}",
                    comment["id"].as_str().unwrap_or_default()
                ),
                origin: BotOrigin {
                    user_id,
                    user_name,
                    place: team.to_owned(),
                    place_label: identifier.to_owned(),
                    thread: issue["id"].as_str().unwrap_or_default().to_owned(),
                },
                text,
                bot_hint,
                posted_at: comment["createdAt"]
                    .as_str()
                    .and_then(|at| chrono::DateTime::parse_from_rfc3339(at).ok())
                    .map(|at| at.with_timezone(&chrono::Utc)),
                caught_up: false,
            },
            email,
        ));
    }
    for issue in data["issues"]["nodes"].as_array().into_iter().flatten() {
        let team = issue["team"]["key"].as_str().unwrap_or_default();
        if !watched(configs, team) {
            continue;
        }
        // The person who assigned the issue to the bot's account is the one asking.
        let Some(assigned) = issue["history"]["nodes"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|entry| entry["toAssignee"]["id"].as_str() == Some(viewer_id))
            .max_by_key(|entry| entry["createdAt"].as_str().unwrap_or_default().to_owned())
        else {
            continue;
        };
        if assigned["createdAt"].as_str().unwrap_or_default() <= since.as_str() {
            continue;
        }
        let (user_id, user_name, email) = person(&assigned["actor"]);
        if user_id.is_empty() {
            continue;
        }
        let identifier = issue["identifier"].as_str().unwrap_or_default();
        let text = format!(
            "{}\n\n{}",
            issue["title"].as_str().unwrap_or_default(),
            issue["description"].as_str().unwrap_or_default()
        );
        found.push((
            Inbound {
                kind: ConnectorKind::Linear,
                event_id: format!(
                    "linear:assigned:{}:{}",
                    issue["id"].as_str().unwrap_or_default(),
                    assigned["createdAt"].as_str().unwrap_or_default()
                ),
                origin: BotOrigin {
                    user_id,
                    user_name,
                    place: team.to_owned(),
                    place_label: identifier.to_owned(),
                    thread: issue["id"].as_str().unwrap_or_default().to_owned(),
                },
                text,
                bot_hint: None,
                posted_at: assigned["createdAt"]
                    .as_str()
                    .and_then(|at| chrono::DateTime::parse_from_rfc3339(at).ok())
                    .map(|at| at.with_timezone(&chrono::Utc)),
                caught_up: false,
            },
            email,
        ));
    }
    for (inbound, email) in found {
        crate::bot_inbound::receive_for_profile(
            db,
            profile_id,
            endpoints,
            creds,
            inbound,
            email.as_deref(),
        )
        .await?;
    }
    save_cursor(
        &*db.lock().await,
        profile_id,
        &(started - chrono::Duration::seconds(30)).to_rfc3339(),
    )
}

/// Checks the key and that each team exists.
pub(crate) async fn test(
    endpoints: &Endpoints,
    key: &str,
    teams: &[String],
) -> Result<Value, String> {
    let client = crate::bot_inbound::http();
    let data = graphql(
        &client,
        &endpoints.linear_api,
        key,
        "query NoyceBotTest { viewer { id name displayName email } teams(first: 100) { nodes { key name } } }",
        json!({}),
    )
    .await?;
    let known: Vec<String> = data["teams"]["nodes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|team| team["key"].as_str().map(str::to_uppercase))
        .collect();
    if let Some(missing) = teams
        .iter()
        .find(|team| !known.contains(&team.trim().to_uppercase()))
    {
        return Err(format!(
            "Linear has no team with the key {missing} for this account.|Use the short team key shown in issue IDs (ENG in ENG-12)."
        ));
    }
    let (_, name, _) = person(&data["viewer"]);
    Ok(json!({
        "ok": true,
        "user": name,
        "message": format!("Connected to Linear as {name}."),
    }))
}
