//! Slack Socket Mode intake for bots: Noyce opens an outbound WebSocket to Slack, so people can
//! mention the bot or message it directly without Noyce having a public URL.
//!
//! Needs an app-level token (`xapp-...`, scope `connections:write`) to listen and the bot token
//! (`xoxb-...`) to reply in threads.

use crate::bot_inbound::{
    ConnectorStatus, Creds, Endpoints, Inbound, set_error_for, set_status_for,
};
use crate::bots::{BotOrigin, ConnectorKind};
use futures_util::{SinkExt, StreamExt};
use noyce_core::profiles::DEFAULT_PROFILE_ID;
use noyce_store::Database;
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::Mutex;
use tokio_tungstenite::tungstenite::Message;

/// Bot token scopes, by their exact Slack names, each for a call or event Noyce uses:
/// - `app_mentions:read`: the `app_mention` event.
/// - `channels:history`, `groups:history`, `im:history`: catch-up reads public channels,
///   private channels and direct messages (`conversations.history` and `.replies`);
///   `im:history` also delivers the `message.im` event.
/// - `channels:read`, `groups:read`, `im:read`: `users.conversations` for catch-up,
///   `conversations.list` for the notification channel picker, and `conversations.info`.
/// - `chat:write`: `chat.postMessage` and `chat.update` for replies and notifications.
/// - `users:read`: `users.info`, so requests show the asker's name.
pub(crate) const BOT_SCOPES: &[&str] = &[
    "app_mentions:read",
    "channels:history",
    "channels:read",
    "chat:write",
    "groups:history",
    "groups:read",
    "im:history",
    "im:read",
    "users:read",
];
/// Optional scope that lets replies show each bot's own name.
pub(crate) const NAME_SCOPE: &str = "chat:write.customize";
/// Events the Slack app must subscribe to: mentions in channels and direct messages. Other
/// channel messages are ignored, so `message.channels` is not asked for.
pub(crate) const BOT_EVENTS: &[&str] = &["app_mention", "message.im"];

/// The Slack app manifest for "Create from manifest": a bot user that people can message
/// directly, Socket Mode on, and exactly the scopes and events above. No interactivity: Noyce's
/// Slack replies have no buttons.
pub(crate) fn app_manifest() -> Value {
    let mut scopes: Vec<&str> = BOT_SCOPES.to_vec();
    scopes.push(NAME_SCOPE);
    json!({
        "display_information": {
            "name": "Noyce",
            "description": "Ask your Noyce coding agents from Slack. Runs on your own computer.",
        },
        "features": {
            "app_home": {
                "home_tab_enabled": false,
                "messages_tab_enabled": true,
                "messages_tab_read_only_enabled": false,
            },
            "bot_user": {"display_name": "Noyce", "always_online": true},
        },
        "oauth_config": {"scopes": {"bot": scopes}},
        "settings": {
            "event_subscriptions": {"bot_events": BOT_EVENTS},
            "org_deploy_enabled": false,
            "socket_mode_enabled": true,
            "token_rotation_enabled": false,
        },
    })
}

const HELLO_TIMEOUT: Duration = Duration::from_secs(10);
const PING_EVERY: Duration = Duration::from_secs(30);

/// A failed connection attempt, with what to do about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SocketError {
    pub message: String,
    pub recovery: String,
    /// Retrying will not help until the owner changes something.
    pub fatal: bool,
}

fn fail(message: &str, recovery: &str, fatal: bool) -> SocketError {
    SocketError {
        message: message.to_owned(),
        recovery: recovery.to_owned(),
        fatal,
    }
}

fn network(detail: &str) -> SocketError {
    fail(
        &format!("Could not reach Slack: {detail}."),
        "Check this computer's internet connection. Noyce keeps retrying on its own.",
        false,
    )
}

fn api_error(code: &str, needed: Option<&str>) -> SocketError {
    match code {
        "invalid_auth" | "not_authed" | "token_revoked" | "token_expired" | "account_inactive" => {
            fail(
                "Slack rejected the token.",
                "Copy a fresh token from your Slack app settings, paste it in Settings, Slack, and choose Test.",
                true,
            )
        }
        "not_allowed_token_type" => fail(
            "That token cannot open a Socket Mode connection.",
            "Use an app-level token (it starts with xapp-) with the connections:write scope, from your Slack app's Basic Information page.",
            true,
        ),
        "missing_scope" => fail(
            &format!(
                "The token is missing the {} scope.",
                needed.unwrap_or("connections:write")
            ),
            "Add the scope in your Slack app settings, reinstall the app, then paste the new token.",
            true,
        ),
        "socket_mode_not_enabled" | "app_not_socket_mode" => fail(
            "Socket Mode is turned off for this Slack app.",
            "In your Slack app settings open Socket Mode and turn it on, then choose Test.",
            true,
        ),
        other => fail(
            &format!("Slack returned an error ({other})."),
            "Choose Test in Settings, Slack to check the tokens.",
            false,
        ),
    }
}

/// Asks Slack for a fresh Socket Mode WebSocket URL.
async fn open_url(
    client: &reqwest::Client,
    api: &str,
    app_token: &str,
) -> Result<String, SocketError> {
    if !app_token.trim().starts_with("xapp-") {
        return Err(api_error("not_allowed_token_type", None));
    }
    let body: Value = client
        .post(format!(
            "{}/apps.connections.open",
            api.trim_end_matches('/')
        ))
        .bearer_auth(app_token.trim())
        .send()
        .await
        .map_err(|_| network("the request failed"))?
        .json()
        .await
        .map_err(|_| network("Slack sent an unexpected answer"))?;
    if body["ok"] != true {
        return Err(api_error(
            body["error"].as_str().unwrap_or("unknown_error"),
            body["needed"].as_str(),
        ));
    }
    body["url"]
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| network("Slack sent no connection address"))
}

/// Bot identity from `auth.test`: `(user_id, user_name, team)`.
pub(crate) async fn auth_test(
    client: &reqwest::Client,
    api: &str,
    bot_token: &str,
) -> Result<(String, String, String), SocketError> {
    let body: Value = client
        .post(format!("{}/auth.test", api.trim_end_matches('/')))
        .bearer_auth(bot_token.trim())
        .send()
        .await
        .map_err(|_| network("the request failed"))?
        .json()
        .await
        .map_err(|_| network("Slack sent an unexpected answer"))?;
    if body["ok"] != true {
        let mut error = api_error(
            body["error"].as_str().unwrap_or("unknown_error"),
            body["needed"].as_str(),
        );
        error.message = format!("Bot token: {}", error.message);
        return Err(error);
    }
    Ok((
        body["user_id"].as_str().unwrap_or_default().to_owned(),
        body["user"].as_str().unwrap_or_default().to_owned(),
        body["team"].as_str().unwrap_or_default().to_owned(),
    ))
}

/// Replies in the request's thread.
pub(crate) async fn post_reply(
    client: &reqwest::Client,
    api: &str,
    bot_token: &str,
    channel: &str,
    thread_ts: &str,
    text: &str,
    username: Option<&str>,
) -> Result<(bool, String), String> {
    let mut message = json!({
        "channel": channel,
        "text": text,
        "unfurl_links": false,
        "unfurl_media": false,
    });
    // Without one it is a message of its own.
    if !thread_ts.is_empty() {
        message["thread_ts"] = json!(thread_ts);
    }
    if let Some(name) = username.filter(|name| !name.trim().is_empty()) {
        message["username"] = json!(name.trim());
    }
    let response = client
        .post(format!("{}/chat.postMessage", api.trim_end_matches('/')))
        .bearer_auth(bot_token.trim())
        .json(&message)
        .send()
        .await
        .map_err(|_| "Slack could not be reached.".to_owned())?;
    if response.status() == reqwest::StatusCode::TOO_MANY_REQUESTS {
        return Err("Slack asked Noyce to slow down. The reply is retried shortly.".into());
    }
    let body: Value = response
        .json()
        .await
        .map_err(|_| "Slack sent an unexpected answer.".to_owned())?;
    if body["ok"] == true {
        // Slack keeps the app's name unless the app has the chat:write.customize scope.
        let named = username.is_some_and(|name| body["message"]["username"] == name.trim());
        return Ok((named, body["ts"].as_str().unwrap_or_default().to_owned()));
    }
    Err(slack_failure(&body))
}

/// Replaces the text of a message the bot posted. The sender name stays as it was posted.
pub(crate) async fn update_message(
    client: &reqwest::Client,
    api: &str,
    bot_token: &str,
    channel: &str,
    ts: &str,
    text: &str,
) -> Result<(), String> {
    let response = client
        .post(format!("{}/chat.update", api.trim_end_matches('/')))
        .bearer_auth(bot_token.trim())
        .json(&json!({"channel": channel, "ts": ts, "text": text}))
        .send()
        .await
        .map_err(|_| "Slack could not be reached.".to_owned())?;
    if response.status() == reqwest::StatusCode::TOO_MANY_REQUESTS {
        return Err("Slack asked Noyce to slow down. The update is retried shortly.".into());
    }
    let body: Value = response
        .json()
        .await
        .map_err(|_| "Slack sent an unexpected answer.".to_owned())?;
    if body["ok"] == true {
        return Ok(());
    }
    Err(slack_failure(&body))
}

/// A Slack Web API error in plain words.
fn slack_failure(body: &Value) -> String {
    match body["error"].as_str().unwrap_or("unknown_error") {
        "not_in_channel" | "channel_not_found" => {
            "The bot is not in that channel. Invite it with /invite and the bot's name.".into()
        }
        "missing_scope" => format!(
            "The bot token is missing the {} scope. Add it in your Slack app and reinstall.",
            body["needed"].as_str().unwrap_or("chat:write")
        ),
        "invalid_auth" | "token_revoked" | "not_authed" => {
            "Slack rejected the bot token. Paste a fresh one in Settings, Slack.".into()
        }
        other => format!("Slack returned an error ({other})."),
    }
}

/// Slack's markup back to plain text, without the bot's own mention.
fn clean_text(raw: &str, bot_user_id: &str) -> String {
    let without = raw.replace(&format!("<@{bot_user_id}>"), " ");
    without
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Turns an `events_api` payload into a request, or `None` for events the bot ignores.
pub(crate) fn parse_event(payload: &Value, bot_user_id: &str) -> Option<Inbound> {
    let event = &payload["event"];
    let kind = event["type"].as_str()?;
    let direct = kind == "message" && event["channel_type"] == "im";
    if kind != "app_mention" && !direct {
        return None;
    }
    // Edits, joins, and messages from bots (including this one) never start work.
    if event.get("subtype").is_some_and(|v| !v.is_null())
        || event.get("bot_id").is_some_and(|v| !v.is_null())
    {
        return None;
    }
    let user = event["user"].as_str().filter(|user| !user.is_empty())?;
    if user == bot_user_id {
        return None;
    }
    let channel = event["channel"].as_str()?;
    let ts = event["ts"].as_str()?;
    let text = clean_text(event["text"].as_str().unwrap_or_default(), bot_user_id);
    if text.is_empty() {
        return None;
    }
    Some(Inbound {
        kind: ConnectorKind::Slack,
        // One ID per message, the same whether it arrives live or on catch-up.
        event_id: format!("slack:{channel}:{ts}"),
        origin: BotOrigin {
            user_id: user.to_owned(),
            user_name: String::new(),
            place: channel.to_owned(),
            place_label: if direct {
                "a direct message".into()
            } else {
                format!("channel {channel}")
            },
            thread: event["thread_ts"].as_str().unwrap_or(ts).to_owned(),
        },
        text,
        bot_hint: None,
        posted_at: None,
        caught_up: false,
    })
}

/// Best-effort display names (`users:read`, `channels:read`); IDs are used when they fail.
pub(crate) async fn decorate(
    client: &reqwest::Client,
    api: &str,
    token: &str,
    origin: &mut BotOrigin,
) {
    let api = api.trim_end_matches('/');
    let lookup = |url: String| async move {
        let reply = tokio::time::timeout(
            Duration::from_secs(4),
            client.get(url).bearer_auth(token).send(),
        )
        .await
        .ok()?
        .ok()?;
        reply.json::<Value>().await.ok()
    };
    if let Some(body) = lookup(format!("{api}/users.info?user={}", origin.user_id)).await {
        let profile = &body["user"]["profile"];
        let name = profile["display_name"]
            .as_str()
            .filter(|n| !n.is_empty())
            .or_else(|| body["user"]["real_name"].as_str())
            .or_else(|| body["user"]["name"].as_str());
        if let Some(name) = name {
            origin.user_name = format!("@{name}");
        }
    }
    if origin.place_label.starts_with("channel ")
        && let Some(body) =
            lookup(format!("{api}/conversations.info?channel={}", origin.place)).await
        && let Some(name) = body["channel"]["name"].as_str()
    {
        origin.place_label = format!("#{name}");
    }
}

enum End {
    /// Slack asked for a reconnect (routine refresh).
    Reconnect,
}

/// One Socket Mode connection: acknowledge every envelope, hand events to intake.
async fn session(
    db: &Arc<Mutex<Database>>,
    endpoints: &Endpoints,
    profile_id: &str,
    app_token: &str,
    creds: &Creds,
) -> Result<End, SocketError> {
    let client = crate::bot_inbound::http();
    let bot_token = creds.slack_bot.as_deref().ok_or_else(|| {
        fail(
            "Noyce has no Slack bot token, so the bot could not reply.",
            "In Settings, Slack choose Bot token, paste the xoxb- token, and save.",
            true,
        )
    })?;
    let (bot_user_id, bot_name, team) = auth_test(&client, &endpoints.slack_api, bot_token).await?;
    let url = open_url(&client, &endpoints.slack_api, app_token).await?;
    let (mut socket, _) = tokio_tungstenite::connect_async(url.as_str())
        .await
        .map_err(|_| network("the Socket Mode connection failed"))?;
    let mut ping = tokio::time::interval(PING_EVERY);
    ping.tick().await;
    let mut heard = Instant::now();
    // Set once catch-up has handled what was missed; only then does listening time move on.
    let caught_up = Arc::new(std::sync::atomic::AtomicBool::new(false));
    loop {
        let message = tokio::select! {
            message = socket.next() => message,
            _ = ping.tick() => {
                // Slack answers every ping, so silence means the connection is gone (after
                // sleep or a network change) even though no error arrived.
                if heard.elapsed() > PING_EVERY * 2 + Duration::from_secs(15) {
                    tracing::info!("slack socket went quiet; reconnecting");
                    return Ok(End::Reconnect);
                }
                socket.send(Message::Ping(Vec::new().into())).await.map_err(|_| network("the connection dropped"))?;
                if caught_up.load(std::sync::atomic::Ordering::SeqCst) {
                    crate::slack_catchup::mark_listening_for_profile(&*db.lock().await, profile_id);
                }
                continue;
            }
        };
        let Some(message) = message else {
            tracing::info!("slack socket closed; reconnecting");
            return Ok(End::Reconnect);
        };
        heard = Instant::now();
        let text = match message.map_err(|_| network("the connection dropped"))? {
            Message::Text(text) => text.to_string(),
            Message::Close(_) => {
                tracing::info!("slack closed the socket; reconnecting");
                return Ok(End::Reconnect);
            }
            _ => continue,
        };
        let Ok(envelope) = serde_json::from_str::<Value>(&text) else {
            continue;
        };
        // Acknowledge first: Slack retries envelopes that are not acknowledged within 3 seconds.
        if let Some(id) = envelope["envelope_id"].as_str() {
            socket
                .send(Message::Text(json!({"envelope_id": id}).to_string().into()))
                .await
                .map_err(|_| network("the connection dropped"))?;
        }
        match envelope["type"].as_str() {
            Some("hello") => {
                set_status_for(profile_id, ConnectorKind::Slack, |status| {
                    status.state = "connected".into();
                    status.detail = format!("Connected to {team} as @{bot_name}");
                    status.last_error = None;
                    status.recovery = None;
                });
                // Answer what was asked while Noyce was not listening.
                tokio::spawn(crate::slack_catchup::catch_up_for_profile(
                    db.clone(),
                    endpoints.clone(),
                    creds.clone(),
                    profile_id.to_owned(),
                    bot_token.to_owned(),
                    bot_user_id.clone(),
                    caught_up.clone(),
                ));
            }
            Some("disconnect") => return Ok(End::Reconnect),
            Some("events_api") => {
                if let Some(mut inbound) = parse_event(&envelope["payload"], &bot_user_id) {
                    decorate(
                        &client,
                        &endpoints.slack_api,
                        bot_token,
                        &mut inbound.origin,
                    )
                    .await;
                    if let Err(error) = crate::bot_inbound::receive_for_profile(
                        db, profile_id, endpoints, creds, inbound, None,
                    )
                    .await
                    {
                        tracing::warn!("slack request not stored: {error}");
                    }
                }
            }
            _ => {}
        }
    }
}

/// Keeps a Socket Mode connection open, reconnecting with backoff.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) async fn run(
    db: Arc<Mutex<Database>>,
    endpoints: Endpoints,
    app_token: String,
    creds: Creds,
) {
    run_for_profile(
        db,
        endpoints,
        DEFAULT_PROFILE_ID.to_owned(),
        app_token,
        creds,
    )
    .await;
}

/// Profile-scoped Socket Mode runner.
pub(crate) async fn run_for_profile(
    db: Arc<Mutex<Database>>,
    endpoints: Endpoints,
    profile_id: String,
    app_token: String,
    creds: Creds,
) {
    let mut backoff = 1_u64;
    loop {
        set_status_for(&profile_id, ConnectorKind::Slack, |status| {
            if status.state != "error" {
                *status = ConnectorStatus {
                    state: "connecting".into(),
                    last_event_at: status.last_event_at.clone(),
                    ..ConnectorStatus::default()
                };
            }
        });
        match session(&db, &endpoints, &profile_id, &app_token, &creds).await {
            Ok(End::Reconnect) => backoff = 1,
            Err(error) => {
                set_error_for(
                    &profile_id,
                    ConnectorKind::Slack,
                    &error.message,
                    &error.recovery,
                );
                let cap = if error.fatal { 300 } else { 60 };
                tokio::time::sleep(Duration::from_secs(backoff)).await;
                backoff = (backoff * 2).min(cap);
            }
        }
    }
}

/// Opens a real Socket Mode connection, waits for Slack's hello, and reports who the bot is.
pub(crate) async fn test(
    endpoints: &Endpoints,
    app_token: &str,
    bot_token: Option<&str>,
) -> Result<Value, SocketError> {
    let client = crate::bot_inbound::http();
    let url = open_url(&client, &endpoints.slack_api, app_token).await?;
    let (mut socket, _) = tokio_tungstenite::connect_async(url.as_str())
        .await
        .map_err(|_| network("the Socket Mode connection failed"))?;
    let hello = tokio::time::timeout(HELLO_TIMEOUT, async {
        while let Some(Ok(message)) = socket.next().await {
            if let Message::Text(text) = message
                && let Ok(value) = serde_json::from_str::<Value>(&text)
                && value["type"] == "hello"
            {
                return Some(value);
            }
        }
        None
    })
    .await
    .ok()
    .flatten();
    let _ = socket.close(None).await;
    let hello = hello.ok_or_else(|| {
        fail(
            "Slack opened the connection but never said hello.",
            "Check that Socket Mode is on in your Slack app, then choose Test again.",
            false,
        )
    })?;
    let app_id = hello["connection_info"]["app_id"]
        .as_str()
        .unwrap_or_default();
    let Some(bot_token) = bot_token else {
        return Ok(json!({
            "ok": true,
            "app_id": app_id,
            "message": "Socket Mode works. Add the bot token (xoxb-) so the bot can reply in threads.",
        }));
    };
    let (_, user, team) = auth_test(&client, &endpoints.slack_api, bot_token).await?;
    Ok(json!({
        "ok": true,
        "app_id": app_id,
        "workspace": team,
        "bot_user": user,
        "message": format!("Socket Mode works. Connected to {team} as @{user}."),
    }))
}

#[cfg(test)]
mod manifest_tests {
    use super::*;

    #[test]
    fn manifest_has_exactly_the_scopes_and_events_noyce_uses() {
        let manifest = app_manifest();
        let scopes: Vec<&str> = manifest["oauth_config"]["scopes"]["bot"]
            .as_array()
            .expect("scopes")
            .iter()
            .filter_map(Value::as_str)
            .collect();
        assert_eq!(
            scopes,
            [
                "app_mentions:read",
                "channels:history",
                "channels:read",
                "chat:write",
                "groups:history",
                "groups:read",
                "im:history",
                "im:read",
                "users:read",
                "chat:write.customize",
            ]
        );
        assert_eq!(
            manifest["settings"]["event_subscriptions"]["bot_events"],
            json!(["app_mention", "message.im"])
        );
        assert_eq!(manifest["settings"]["socket_mode_enabled"], true);
        assert_eq!(manifest["settings"]["org_deploy_enabled"], false);
        assert_eq!(manifest["settings"]["token_rotation_enabled"], false);
        assert!(manifest["settings"].get("interactivity").is_none());
        assert_eq!(manifest["display_information"]["name"], "Noyce");
        assert!(manifest["features"]["bot_user"].is_object());
        assert_eq!(
            manifest["features"]["app_home"]["messages_tab_enabled"],
            true
        );
        let description = manifest["display_information"]["description"]
            .as_str()
            .expect("description");
        assert!(description.len() <= 140, "Slack caps the short description");
    }

    #[test]
    fn manifest_covers_every_scope_catch_up_can_ask_for() {
        // The scopes catch-up names when Slack refuses a call must all be in the manifest.
        for scope in [
            "channels:read",
            "channels:history",
            "groups:history",
            "im:history",
        ] {
            assert!(BOT_SCOPES.contains(&scope), "{scope} missing");
        }
    }
}
