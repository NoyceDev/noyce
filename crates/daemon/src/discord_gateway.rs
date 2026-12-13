//! Discord Gateway intake for bots: Noyce opens an outbound WebSocket to Discord, so people can
//! mention the bot, message it directly, use `/noyce`, and click Approve or Deny, without Noyce
//! having a public URL.
//!
//! Reconnects resume the session where possible: Discord allows only about 1000 fresh logins
//! (IDENTIFY) a day per bot, and a laptop that sleeps reconnects often.

use crate::bot_inbound::{ConnectorStatus, Creds, Endpoints, set_error_for, set_status_for};
use crate::bots::ConnectorKind;
use crate::discord::{DiscordError, bad_token, network};
use futures_util::{SinkExt, StreamExt};
use noyce_core::profiles::DEFAULT_PROFILE_ID;
use noyce_store::Database;
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Mutex;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;

const HELLO_TIMEOUT: Duration = Duration::from_secs(10);
const READY_TIMEOUT: Duration = Duration::from_secs(15);

/// What a Gateway close code means for Noyce.
pub(crate) fn close_error(code: u16) -> Option<DiscordError> {
    match code {
        4004 => Some(bad_token()),
        4013 | 4014 => Some(DiscordError::new(
            "Discord refused the intents Noyce asked for.",
            "Noyce needs no privileged intent. In the developer portal, open your app, choose Bot, and check that the app is a bot application, then choose Test connection again.",
            true,
        )),
        4010 | 4011 => Some(DiscordError::new(
            "The bot is in too many servers for one connection.",
            "Noyce supports bots in fewer than 2500 servers. Use a separate bot application for Noyce.",
            true,
        )),
        4012 => Some(DiscordError::new(
            "Discord no longer accepts this Gateway version.",
            "Update Noyce to the latest version.",
            true,
        )),
        _ => None,
    }
}

/// A session Discord lets Noyce resume after a reconnect.
#[derive(Debug, Clone)]
struct Resume {
    session_id: String,
    seq: Option<u64>,
    url: String,
}

enum End {
    /// Reconnect and resume the same session.
    Resume,
    /// Reconnect with a fresh login.
    Fresh,
}

type Socket =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

async fn connect(url: &str) -> Result<Socket, DiscordError> {
    let address = format!("{}/?v=10&encoding=json", url.trim_end_matches('/'));
    tokio_tungstenite::connect_async(address.as_str())
        .await
        .map(|(socket, _)| socket)
        .map_err(|_| network("the Gateway connection failed"))
}

async fn send(socket: &mut Socket, payload: &Value) -> Result<(), DiscordError> {
    socket
        .send(Message::Text(payload.to_string().into()))
        .await
        .map_err(|_| network("the connection dropped"))
}

/// Waits for `HELLO` and returns the heartbeat interval.
async fn hello(socket: &mut Socket) -> Result<Duration, DiscordError> {
    let wait = tokio::time::timeout(HELLO_TIMEOUT, async {
        while let Some(Ok(message)) = socket.next().await {
            if let Message::Text(text) = message
                && let Ok(value) = serde_json::from_str::<Value>(&text)
                && value["op"] == 10
            {
                return value["d"]["heartbeat_interval"].as_u64();
            }
        }
        None
    })
    .await
    .ok()
    .flatten();
    let interval = wait.ok_or_else(|| {
        DiscordError::new(
            "Discord opened the connection but never said hello.",
            "Noyce retries on its own. Check discordstatus.com if it keeps happening.",
            false,
        )
    })?;
    Ok(Duration::from_millis(interval.max(100)))
}

fn identify(token: &str) -> Value {
    json!({"op": 2, "d": {
        "token": token.trim(),
        "intents": crate::discord::INTENTS,
        "properties": {"os": std::env::consts::OS, "browser": "noyce", "device": "noyce"},
    }})
}

fn close_code(frame: Option<&tokio_tungstenite::tungstenite::protocol::CloseFrame>) -> u16 {
    frame.map_or(1000, |frame| u16::from(frame.code))
}

/// One Gateway connection: keep the heartbeat, hand messages and interactions to intake.
async fn session(
    db: &Arc<Mutex<Database>>,
    endpoints: &Endpoints,
    profile_id: &str,
    token: &str,
    creds: &Creds,
    resume: &mut Option<Resume>,
) -> Result<End, DiscordError> {
    let client = crate::bot_inbound::http();
    let api = endpoints.discord_api.as_str();
    let (bot_id, bot_name) = crate::discord::me(&client, api, token).await?;
    let app_id = crate::discord::application_for_profile(&client, api, profile_id, token).await?;
    let url = match resume.as_ref() {
        Some(resume) if crate::discord::secure_gateway(api, &resume.url) => resume.url.clone(),
        _ => crate::discord::gateway_url(&client, api, token).await?,
    };
    let mut socket = connect(&url).await?;
    let interval = hello(&mut socket).await?;
    match resume.as_ref() {
        Some(previous) => {
            send(
                &mut socket,
                &json!({"op": 6, "d": {"token": token.trim(), "session_id": previous.session_id, "seq": previous.seq}}),
            )
            .await?;
        }
        None => send(&mut socket, &identify(token)).await?,
    }
    let mut beat = tokio::time::interval_at(tokio::time::Instant::now() + interval, interval);
    let mut acked = true;
    // Set once catch-up has handled what was missed; only then does listening time move on.
    let caught_up = Arc::new(std::sync::atomic::AtomicBool::new(resume.is_some()));
    loop {
        let message = tokio::select! {
            message = socket.next() => message,
            _ = beat.tick() => {
                // No answer to the last heartbeat: the connection is dead even if no error came
                // (after sleep or a network change).
                if !acked {
                    tracing::info!("discord gateway went quiet; resuming");
                    let _ = socket.close(None).await;
                    return Ok(End::Resume);
                }
                acked = false;
                if caught_up.load(std::sync::atomic::Ordering::SeqCst) {
                    crate::discord_catchup::mark_listening_for_profile(&*db.lock().await, profile_id);
                }
                let seq = resume.as_ref().and_then(|resume| resume.seq);
                send(&mut socket, &json!({"op": 1, "d": seq})).await?;
                continue;
            }
        };
        let Some(message) = message else {
            return Ok(End::Resume);
        };
        let text = match message.map_err(|_| network("the connection dropped"))? {
            Message::Text(text) => text.to_string(),
            Message::Close(frame) => {
                let code = close_code(frame.as_ref());
                if let Some(error) = close_error(code) {
                    *resume = None;
                    return Err(error);
                }
                // An invalid sequence or a timed-out session cannot be resumed.
                if matches!(code, 4007 | 4009) {
                    *resume = None;
                    return Ok(End::Fresh);
                }
                return Ok(End::Resume);
            }
            _ => continue,
        };
        let Ok(frame) = serde_json::from_str::<Value>(&text) else {
            continue;
        };
        match frame["op"].as_u64() {
            Some(0) => {
                if let (Some(seq), Some(state)) = (frame["s"].as_u64(), resume.as_mut()) {
                    state.seq = Some(seq);
                }
                let data = &frame["d"];
                match frame["t"].as_str().unwrap_or_default() {
                    "READY" => {
                        *resume = Some(Resume {
                            session_id: data["session_id"].as_str().unwrap_or_default().to_owned(),
                            seq: frame["s"].as_u64(),
                            url: data["resume_gateway_url"]
                                .as_str()
                                .map_or_else(|| url.clone(), str::to_owned),
                        });
                        // A fresh login missed whatever came while Noyce was away; a resumed
                        // session gets it replayed by Discord instead.
                        tokio::spawn(crate::discord_catchup::catch_up_for_profile(
                            db.clone(),
                            endpoints.clone(),
                            creds.clone(),
                            profile_id.to_owned(),
                            token.to_owned(),
                            bot_id.clone(),
                            caught_up.clone(),
                        ));
                        let servers = data["guilds"].as_array().map_or(0, Vec::len);
                        set_status_for(profile_id, ConnectorKind::Discord, |status| {
                            status.state = "connected".into();
                            status.detail = format!(
                                "Connected as @{bot_name} in {servers} server{}",
                                if servers == 1 { "" } else { "s" }
                            );
                            status.last_error = None;
                            status.recovery = None;
                            status.note = (servers == 0).then(|| {
                                "The bot is not in any server yet. Open the install link in Settings, Discord to add it. Direct messages still work.".to_owned()
                            });
                        });
                    }
                    "RESUMED" => set_status_for(profile_id, ConnectorKind::Discord, |status| {
                        status.state = "connected".into();
                        status.last_error = None;
                        status.recovery = None;
                    }),
                    "GUILD_CREATE" => {
                        crate::discord::learn_bot_roles(data, &bot_id);
                        let guild = data["id"].as_str().unwrap_or_default().to_owned();
                        let (client, api, token, app_id, profile_id) = (
                            client.clone(),
                            api.to_owned(),
                            token.to_owned(),
                            app_id.clone(),
                            profile_id.to_owned(),
                        );
                        tokio::spawn(async move {
                            if let Err(error) = crate::discord::register_commands(
                                &client, &api, &token, &app_id, &guild,
                            )
                            .await
                            {
                                set_status_for(&profile_id, ConnectorKind::Discord, |status| {
                                    status.note = Some(error.text());
                                });
                            }
                        });
                    }
                    "MESSAGE_CREATE" => {
                        if let Some(mut inbound) =
                            crate::discord::parse_or_log(data, &bot_id, "live")
                        {
                            let (db, endpoints, creds, client, token, profile_id) = (
                                db.clone(),
                                endpoints.clone(),
                                creds.clone(),
                                client.clone(),
                                token.to_owned(),
                                profile_id.to_owned(),
                            );
                            // Off the read loop, so heartbeats keep going while intake works.
                            tokio::spawn(async move {
                                crate::discord::decorate(
                                    &client,
                                    &endpoints.discord_api,
                                    &token,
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
                                    tracing::warn!("discord request not stored: {error}");
                                }
                            });
                        }
                    }
                    "INTERACTION_CREATE" => {
                        tokio::spawn(crate::discord::interaction_for_profile(
                            db.clone(),
                            endpoints.clone(),
                            creds.clone(),
                            profile_id.to_owned(),
                            token.to_owned(),
                            data.clone(),
                        ));
                    }
                    _ => {}
                }
            }
            // Discord asks for a heartbeat now.
            Some(1) => {
                let seq = resume.as_ref().and_then(|resume| resume.seq);
                send(&mut socket, &json!({"op": 1, "d": seq})).await?;
            }
            Some(7) => {
                let _ = socket.close(None).await;
                return Ok(End::Resume);
            }
            Some(9) => {
                let _ = socket.close(None).await;
                if frame["d"] == true {
                    return Ok(End::Resume);
                }
                *resume = None;
                // Discord asks clients to wait a moment before logging in again.
                tokio::time::sleep(Duration::from_secs(2)).await;
                return Ok(End::Fresh);
            }
            Some(11) => acked = true,
            _ => {}
        }
    }
}

/// Keeps a Gateway connection open, resuming after drops and backing off after failures.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) async fn run(
    db: Arc<Mutex<Database>>,
    endpoints: Endpoints,
    token: String,
    creds: Creds,
) {
    run_for_profile(db, endpoints, DEFAULT_PROFILE_ID.to_owned(), token, creds).await;
}

/// Profile-scoped Discord Gateway runner.
pub(crate) async fn run_for_profile(
    db: Arc<Mutex<Database>>,
    endpoints: Endpoints,
    profile_id: String,
    token: String,
    creds: Creds,
) {
    let mut backoff = 1_u64;
    let mut resume: Option<Resume> = None;
    loop {
        set_status_for(&profile_id, ConnectorKind::Discord, |status| {
            if status.state != "error" && status.state != "connected" {
                *status = ConnectorStatus {
                    state: "connecting".into(),
                    last_event_at: status.last_event_at.clone(),
                    ..ConnectorStatus::default()
                };
            }
        });
        match session(&db, &endpoints, &profile_id, &token, &creds, &mut resume).await {
            Ok(End::Resume | End::Fresh) => {
                backoff = 1;
                // A short pause so a flapping connection cannot spin.
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
            Err(error) => {
                if error.fatal {
                    resume = None;
                }
                set_error_for(
                    &profile_id,
                    ConnectorKind::Discord,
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

/// Logs in over a real Gateway connection, waits for `READY`, and reports who the bot is and
/// how many servers it is in.
pub(crate) async fn test(endpoints: &Endpoints, token: &str) -> Result<Value, DiscordError> {
    let client = crate::bot_inbound::http();
    let api = endpoints.discord_api.as_str();
    let (_, bot_name) = crate::discord::me(&client, api, token).await?;
    let app_id = crate::discord::application(&client, api, token).await?;
    let url = crate::discord::gateway_url(&client, api, token).await?;
    let mut socket = connect(&url).await?;
    hello(&mut socket).await?;
    send(&mut socket, &identify(token)).await?;
    let ready = tokio::time::timeout(READY_TIMEOUT, async {
        while let Some(Ok(message)) = socket.next().await {
            match message {
                Message::Text(text) => {
                    if let Ok(value) = serde_json::from_str::<Value>(&text)
                        && value["t"] == "READY"
                    {
                        return Ok(value["d"].clone());
                    }
                }
                Message::Close(frame) => {
                    let code = close_code(frame.as_ref());
                    return Err(close_error(code)
                        .unwrap_or_else(|| network("Discord closed the connection")));
                }
                _ => {}
            }
        }
        Err(network("Discord closed the connection"))
    })
    .await
    .unwrap_or_else(|_| {
        Err(DiscordError::new(
            "Discord did not finish the login in time.",
            "Choose Test connection again. Check discordstatus.com if it keeps happening.",
            false,
        ))
    });
    let _ = socket
        .close(Some(tokio_tungstenite::tungstenite::protocol::CloseFrame {
            code: CloseCode::Normal,
            reason: "".into(),
        }))
        .await;
    let ready = ready?;
    let servers = ready["guilds"].as_array().map_or(0, Vec::len);
    let install_url = crate::discord::install_url(&app_id);
    let message = if servers == 0 {
        format!(
            "The token works and Noyce logged in as @{bot_name}, but the bot is not in any server yet. Open the install link to add it to your server."
        )
    } else {
        format!(
            "Connected as @{bot_name}. The bot is in {servers} server{}.",
            if servers == 1 { "" } else { "s" }
        )
    };
    Ok(json!({
        "ok": true,
        "bot_user": bot_name,
        "app_id": app_id,
        "servers": servers,
        "install_url": install_url,
        "message": message,
    }))
}
