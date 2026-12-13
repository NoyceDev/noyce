//! Slack catch-up: mentions and direct messages sent while Noyce was off (closed, the computer
//! asleep, or the connection down) never reach Socket Mode. When the connection opens, Noyce
//! reads the history of each conversation the bot is in, from the last moment it was listening,
//! and sends what it finds through the same intake as live events: the same allow list, the
//! same event ID per message (so nothing runs twice), and the rules for requests made while
//! Noyce was off.

use crate::bot_inbound::{Creds, Endpoints, Inbound};
use crate::bots::ConnectorKind;
use noyce_store::Database;
use serde_json::Value;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Mutex;

/// The Slack timestamp up to which Noyce was listening.
const SEEN_KEY: &str = "bot_slack_listening_until";
/// Most messages read per conversation on one catch-up.
const PAGE: usize = 200;

/// Now as a Slack timestamp (`seconds.micros`).
pub(crate) fn now_ts() -> String {
    let now = chrono::Utc::now();
    format!("{}.{:06}", now.timestamp(), now.timestamp_subsec_micros())
}

/// A Slack timestamp as a time.
pub(crate) fn ts_time(ts: &str) -> Option<chrono::DateTime<chrono::Utc>> {
    let (secs, micros) = ts.split_once('.').unwrap_or((ts, "0"));
    let micros: u32 = format!("{micros:0<6}").get(..6)?.parse().ok()?;
    chrono::DateTime::from_timestamp(secs.parse().ok()?, micros * 1000)
}

pub(crate) fn listening_until_for_profile(db: &Database, profile_id: &str) -> Option<String> {
    db.get_profile_pref(profile_id, SEEN_KEY).ok().flatten()
}

/// Records that Noyce was listening up to now for `profile_id`.
pub(crate) fn mark_listening_for_profile(db: &Database, profile_id: &str) {
    if let Err(error) = db.set_profile_pref(profile_id, SEEN_KEY, &now_ts()) {
        tracing::warn!("slack listening time not saved: {error}");
    }
}

/// A message from history that asks the bot: a mention, or anything in a direct message.
pub(crate) fn request_from(
    message: &Value,
    channel: &str,
    direct: bool,
    bot_user_id: &str,
) -> Option<Inbound> {
    if message.get("subtype").is_some_and(|v| !v.is_null())
        || message.get("bot_id").is_some_and(|v| !v.is_null())
    {
        return None;
    }
    let user = message["user"].as_str().filter(|user| !user.is_empty())?;
    let raw = message["text"].as_str().unwrap_or_default();
    if user == bot_user_id || (!direct && !raw.contains(&format!("<@{bot_user_id}>"))) {
        return None;
    }
    let ts = message["ts"].as_str()?;
    let mut payload = serde_json::json!({
        "event_id": "",
        "event": {
            "type": if direct { "message" } else { "app_mention" },
            "channel_type": if direct { "im" } else { "channel" },
            "user": user, "text": raw, "ts": ts, "channel": channel,
        }
    });
    if let Some(thread) = message["thread_ts"].as_str() {
        payload["event"]["thread_ts"] = Value::from(thread);
    }
    let mut inbound = crate::slack_socket::parse_event(&payload, bot_user_id)?;
    inbound.posted_at = ts_time(ts);
    inbound.caught_up = true;
    Some(inbound)
}

async fn call(
    client: &reqwest::Client,
    api: &str,
    token: &str,
    method: &str,
    query: &[(&str, &str)],
) -> Result<Value, String> {
    let url =
        reqwest::Url::parse_with_params(&format!("{}/{method}", api.trim_end_matches('/')), query)
            .map_err(|_| "the Slack address is not valid".to_owned())?;
    let reply = tokio::time::timeout(
        Duration::from_secs(15),
        client.get(url).bearer_auth(token).send(),
    )
    .await
    .map_err(|_| "Slack did not answer in time".to_owned())?
    .map_err(|_| "the request failed".to_owned())?;
    let body: Value = reply
        .json()
        .await
        .map_err(|_| "Slack sent an unexpected answer".to_owned())?;
    match body["error"].as_str() {
        _ if body["ok"] == true => Ok(body),
        // Slack names the scope it wanted; keep it so the Bots tab can say which to add.
        Some("missing_scope") => Err(format!(
            "missing_scope:{}",
            body["needed"].as_str().unwrap_or_default()
        )),
        error => Err(error.unwrap_or("unknown_error").to_owned()),
    }
}

/// The scope Slack refused, from a `missing_scope` error, or the given fallback.
fn missing(error: &str, fallback: &'static str) -> Option<String> {
    let needed = error.strip_prefix("missing_scope")?.trim_start_matches(':');
    Some(if needed.is_empty() { fallback } else { needed }.to_owned())
}

fn note_missing(caught: &mut CaughtUp, scope: Option<String>) {
    if let Some(scope) = scope.filter(|scope| !caught.missing_scopes.contains(scope)) {
        caught.missing_scopes.push(scope);
    }
}

/// Conversations the bot is a member of, as `(id, is_direct, is_private)`.
async fn conversations(
    client: &reqwest::Client,
    api: &str,
    token: &str,
    caught: &mut CaughtUp,
) -> Vec<(String, bool, bool)> {
    let mut found = Vec::new();
    // Each type needs its own read scope. Private channels and direct messages are optional,
    // so only a missing `channels:read` is reported; a private channel or direct message the
    // app can list but not read is reported below by its history scope.
    for (kind, scope) in [
        ("public_channel", Some("channels:read")),
        ("private_channel", None),
        ("im", None),
    ] {
        let body = match call(
            client,
            api,
            token,
            "users.conversations",
            &[
                ("types", kind),
                ("exclude_archived", "true"),
                ("limit", "200"),
            ],
        )
        .await
        {
            Ok(body) => body,
            Err(error) => {
                if let Some(fallback) = scope {
                    note_missing(caught, missing(&error, fallback));
                }
                continue;
            }
        };
        for channel in body["channels"].as_array().into_iter().flatten() {
            if let Some(id) = channel["id"].as_str() {
                found.push((id.to_owned(), kind == "im", kind == "private_channel"));
            }
        }
    }
    found
}

/// What catch-up found, and the history scopes Slack refused.
#[derive(Debug, Default)]
pub(crate) struct CaughtUp {
    pub requests: Vec<Inbound>,
    pub missing_scopes: Vec<String>,
}

/// Reads every conversation's history (and the threads in it) since `oldest`.
pub(crate) async fn read_missed(
    client: &reqwest::Client,
    api: &str,
    token: &str,
    bot_user_id: &str,
    oldest: &str,
) -> CaughtUp {
    let mut caught = CaughtUp::default();
    for (channel, direct, private) in conversations(client, api, token, &mut caught).await {
        let history = match call(
            client,
            api,
            token,
            "conversations.history",
            &[
                ("channel", channel.as_str()),
                ("oldest", oldest),
                ("limit", &PAGE.to_string()),
            ],
        )
        .await
        {
            Ok(body) => body,
            Err(error) => {
                let fallback = if direct {
                    "im:history"
                } else if private {
                    "groups:history"
                } else {
                    "channels:history"
                };
                note_missing(&mut caught, missing(&error, fallback));
                continue;
            }
        };
        let oldest_time = ts_time(oldest);
        for message in history["messages"].as_array().into_iter().flatten() {
            if let Some(inbound) = request_from(message, &channel, direct, bot_user_id) {
                caught.requests.push(inbound);
            }
            // Replies posted since `oldest` in a thread that started earlier or later.
            let replied = message["latest_reply"]
                .as_str()
                .and_then(ts_time)
                .zip(oldest_time)
                .is_some_and(|(latest, since)| latest > since);
            let Some(thread) = message["ts"].as_str().filter(|_| replied) else {
                continue;
            };
            let Ok(replies) = call(
                client,
                api,
                token,
                "conversations.replies",
                &[
                    ("channel", channel.as_str()),
                    ("ts", thread),
                    ("oldest", oldest),
                ],
            )
            .await
            else {
                continue;
            };
            for reply in replies["messages"].as_array().into_iter().flatten() {
                if reply["ts"].as_str() == Some(thread) {
                    continue;
                }
                if let Some(inbound) = request_from(reply, &channel, direct, bot_user_id) {
                    caught.requests.push(inbound);
                }
            }
        }
    }
    caught.requests.sort_by_key(|inbound| inbound.posted_at);
    caught
}

/// The Bots tab note when a history scope is missing, or `None` when catch-up can read.
pub(crate) fn scope_note(names: &[String]) -> Option<String> {
    if names.is_empty() {
        return None;
    }
    let named: Vec<String> = names
        .iter()
        .map(|scope| {
            let place = match scope.split(':').next() {
                Some("groups") => " (private channels)",
                Some("im") => " (direct messages)",
                Some("channels") => " (public channels)",
                _ => "",
            };
            format!("{scope}{place}")
        })
        .collect();
    Some(format!(
        "Mentions sent while Noyce was off cannot be answered: the Slack app is missing the {} bot scope{}. Add {} under OAuth & Permissions in your Slack app settings, then reinstall the app.",
        named.join(" and "),
        if names.len() == 1 { "" } else { "s" },
        if names.len() == 1 { "it" } else { "them" },
    ))
}

/// Profile-scoped catch-up after Socket Mode connects, clamped to any takeover time.
pub(crate) async fn catch_up_for_profile(
    db: Arc<Mutex<Database>>,
    endpoints: Endpoints,
    creds: Creds,
    profile_id: String,
    bot_token: String,
    bot_user_id: String,
    done: Arc<std::sync::atomic::AtomicBool>,
) {
    let client = crate::bot_inbound::http();
    let started = now_ts();
    let Some(raw_oldest) = listening_until_for_profile(&*db.lock().await, &profile_id) else {
        // First connection ever: nothing was missed yet.
        mark_listening_for_profile(&*db.lock().await, &profile_id);
        done.store(true, std::sync::atomic::Ordering::SeqCst);
        return;
    };
    let oldest = match crate::bot_lease::took_over_at(&profile_id, ConnectorKind::Slack) {
        Some(took) if ts_time(&raw_oldest).is_none_or(|at| at < took) => {
            format!("{}.{:06}", took.timestamp(), took.timestamp_subsec_micros())
        }
        _ => raw_oldest,
    };
    let caught = read_missed(
        &client,
        &endpoints.slack_api,
        &bot_token,
        &bot_user_id,
        &oldest,
    )
    .await;
    crate::bot_inbound::set_status_for(&profile_id, ConnectorKind::Slack, |status| {
        status.catch_up_note = scope_note(&caught.missing_scopes);
    });
    for mut inbound in caught.requests {
        crate::slack_socket::decorate(
            &client,
            &endpoints.slack_api,
            &bot_token,
            &mut inbound.origin,
        )
        .await;
        if let Err(error) = crate::bot_inbound::receive_for_profile(
            &db,
            &profile_id,
            &endpoints,
            &creds,
            inbound,
            None,
        )
        .await
        {
            tracing::warn!("slack catch-up request not stored: {error}");
        }
    }
    // Only now is everything up to the start of this catch-up handled.
    if let Err(error) = db
        .lock()
        .await
        .set_profile_pref(&profile_id, SEEN_KEY, &started)
    {
        tracing::warn!("slack listening time not saved: {error}");
    }
    done.store(true, std::sync::atomic::Ordering::SeqCst);
}
