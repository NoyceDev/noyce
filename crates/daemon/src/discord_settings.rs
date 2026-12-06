//! Settings, Discord: the same commands for the desktop app (`POST /api/v1/command`) and phones
//! over encrypted Remote. The bot token goes straight into the system credential store and is
//! never sent back; only whether one is set.

use crate::bot_inbound::{DISCORD_TOKEN_KEY, Endpoints};
use noyce_store::Database;
use serde_json::{Value, json};
use std::sync::Arc;
use tokio::sync::Mutex;

/// Three dot-separated parts with no spaces, the shape every Discord bot token has.
pub(crate) fn token_shape(value: &str) -> bool {
    let parts: Vec<&str> = value.split('.').collect();
    parts.len() == 3
        && parts.iter().all(|part| {
            !part.is_empty()
                && part
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        })
}

/// The token as pasted, without a `Bot ` prefix or spaces.
pub(crate) fn clean_token(raw: &str) -> String {
    raw.trim().trim_start_matches("Bot ").trim().to_owned()
}

fn error(message: &str, recovery: &str) -> Value {
    json!({"type": "error", "message": format!("{message} {recovery}"), "recovery": recovery})
}

async fn overview(db: &Arc<Mutex<Database>>) -> Value {
    let saved = crate::bot_inbound::load_secret(DISCORD_TOKEN_KEY)
        .await
        .is_some();
    let notifications = crate::discord_notify::load(&*db.lock().await);
    let status = crate::bot_inbound::status_snapshot();
    json!({
        "type": "discord_settings",
        "token_saved": saved,
        "install_url": crate::discord::known_app_id().map(|id| crate::discord::install_url(&id)),
        "permissions": crate::discord::PERMISSIONS.iter().map(|(name, _)| *name).collect::<Vec<_>>(),
        "status": status.get("discord").cloned().unwrap_or(Value::Null),
        "lease": crate::discord_lease::snapshot(),
        "notifications": notifications,
    })
}

async fn store_secret(value: Option<String>) -> Result<(), Value> {
    let result = tokio::task::spawn_blocking(move || match value {
        Some(value) => noyce_platform::secrets::save_secret(DISCORD_TOKEN_KEY, &value),
        None => noyce_platform::secrets::delete_secret(DISCORD_TOKEN_KEY),
    })
    .await;
    if matches!(result, Ok(Ok(()))) {
        Ok(())
    } else {
        Err(error(
            "The system credential store did not accept the change.",
            "Unlock your system keychain or credential manager, then try again.",
        ))
    }
}

/// Handles one `discord_*` command.
pub(crate) async fn remote_command(db: &Arc<Mutex<Database>>, request: &Value) -> Value {
    let endpoints = Endpoints::default();
    match request["type"].as_str().unwrap_or_default() {
        "discord_settings" => overview(db).await,
        "discord_token_save" => {
            let value = clean_token(request["value"].as_str().unwrap_or_default());
            if !token_shape(&value) {
                return error(
                    "That does not look like a Discord bot token.",
                    "In the Discord developer portal open your app, choose Bot, then Reset Token, and copy that token. The client secret and public key do not work here.",
                );
            }
            if let Err(reply) = store_secret(Some(value)).await {
                return reply;
            }
            crate::discord::remember_app_id(None);
            crate::discord_lease::reset();
            crate::bots::mark_config_changed();
            overview(db).await
        }
        "discord_token_remove" => {
            if let Some(token) = crate::bot_inbound::load_secret(DISCORD_TOKEN_KEY).await {
                crate::discord_lease::release(
                    &crate::bot_inbound::http(),
                    &endpoints.lease_api,
                    &endpoints.home,
                    &token,
                )
                .await;
            }
            if let Err(reply) = store_secret(None).await {
                return reply;
            }
            crate::discord::remember_app_id(None);
            crate::bots::mark_config_changed();
            overview(db).await
        }
        "discord_test" => {
            let Some(token) = crate::bot_inbound::load_secret(DISCORD_TOKEN_KEY).await else {
                return error(
                    "No Discord bot token is saved.",
                    "Paste the token from the Bot page of your app in the Discord developer portal.",
                );
            };
            match crate::discord_gateway::test(&endpoints, &token).await {
                Ok(mut result) => {
                    result["type"] = json!("discord_test");
                    result
                }
                Err(failure) => error(&failure.message, &failure.recovery),
            }
        }
        "discord_take_over" => {
            crate::discord_lease::request_takeover();
            crate::bots::mark_config_changed();
            overview(db).await
        }
        "discord_notifications_save" => {
            let mut settings = crate::discord_notify::load(&*db.lock().await);
            let flag = |key: &str, current: bool| request[key].as_bool().unwrap_or(current);
            settings.enabled = flag("enabled", settings.enabled);
            settings.agent_finished = flag("agent_finished", settings.agent_finished);
            settings.agent_needs_input = flag("agent_needs_input", settings.agent_needs_input);
            settings.agent_errored = flag("agent_errored", settings.agent_errored);
            settings.pr_activity = flag("pr_activity", settings.pr_activity);
            if let Some(channel) = request["channel_id"].as_str() {
                let channel = channel.trim();
                if !channel.is_empty() && !channel.chars().all(|c| c.is_ascii_digit()) {
                    return error(
                        "That is not a Discord channel ID.",
                        "Turn on Developer Mode in Discord (Settings, Advanced), right-click the channel, and choose Copy Channel ID.",
                    );
                }
                channel.clone_into(&mut settings.channel_id);
            }
            if settings.enabled && settings.channel_id.is_empty() {
                return error(
                    "Choose the channel for notifications first.",
                    "Paste its channel ID (right-click the channel, Copy Channel ID).",
                );
            }
            if let Err(message) = crate::discord_notify::save(&*db.lock().await, &settings) {
                return error(&message, "Try again.");
            }
            overview(db).await
        }
        "discord_notify_test" => {
            let settings = crate::discord_notify::load(&*db.lock().await);
            let Some(token) = crate::bot_inbound::load_secret(DISCORD_TOKEN_KEY).await else {
                return error("No Discord bot token is saved.", "Paste it above first.");
            };
            if settings.channel_id.is_empty() {
                return error(
                    "Choose the channel for notifications first.",
                    "Paste its channel ID and save.",
                );
            }
            let event = crate::slack::SlackEvent {
                kind: crate::slack::SlackEventKind::TestMessage,
                project_name: "Noyce".into(),
                project_key: None,
                agent_name: "Settings".into(),
                summary: None,
                link_url: None,
            };
            match crate::discord_notify::send(
                &endpoints.discord_api,
                &token,
                &settings.channel_id,
                &event,
            )
            .await
            {
                Ok(()) => {
                    json!({"type": "discord_notify_test", "ok": true, "message": "Test notification sent."})
                }
                Err(text) => json!({"type": "error", "message": text}),
            }
        }
        _ => error("Unknown Discord command.", "Update Noyce."),
    }
}
