//! Settings, Discord: the same commands for the desktop app (`POST /api/v1/command`) and phones
//! over encrypted Remote. The bot token goes straight into the system credential store and is
//! never sent back; only whether one is set.

use crate::bot_inbound::{DISCORD_TOKEN_KEY, Endpoints};
use crate::bots::ConnectorKind;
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

/// Profile pref holding the Application ID the owner pasted. Not a secret.
const APP_ID_KEY: &str = "discord_app_id";

/// The Application ID pasted in Settings, Discord, if any.
pub(crate) fn saved_app_id(db: &Database, profile_id: &str) -> Option<String> {
    db.get_profile_pref(profile_id, APP_ID_KEY)
        .ok()
        .flatten()
        .filter(|id| !id.trim().is_empty())
}

/// The install link: from the pasted Application ID, or the one the token reported.
pub(crate) fn install_url_for(db: &Database, profile_id: &str) -> Option<String> {
    saved_app_id(db, profile_id)
        .or_else(|| crate::discord::known_app_id_for_profile(profile_id))
        .map(|id| crate::discord::install_url(&id))
}

fn save_app_id(db: &Database, profile_id: &str, id: &str) -> Result<(), Value> {
    let result = if id.is_empty() {
        db.delete_profile_pref(profile_id, APP_ID_KEY)
    } else {
        db.set_profile_pref(profile_id, APP_ID_KEY, id)
    };
    result.map_err(|_| {
        error(
            "Noyce could not save the Application ID.",
            "Try again. If it keeps failing, restart Noyce.",
        )
    })
}

fn error(message: &str, recovery: &str) -> Value {
    json!({"type": "error", "message": format!("{message} {recovery}"), "recovery": recovery})
}

async fn load_profile_discord_token(profile_id: &str) -> Option<String> {
    let pid = profile_id.to_owned();
    tokio::task::spawn_blocking(move || {
        crate::profiles::load_profile_secret(&pid, DISCORD_TOKEN_KEY)
    })
    .await
    .ok()
    .and_then(Result::ok)
    .flatten()
    .filter(|value| !value.trim().is_empty())
}

async fn overview(db: &Arc<Mutex<Database>>, profile_id: &str) -> Value {
    let saved = load_profile_discord_token(profile_id).await.is_some();
    let notifications = crate::discord_notify::load_for_profile(&*db.lock().await, profile_id);
    let (app_id, install_url) = {
        let guard = db.lock().await;
        (
            saved_app_id(&guard, profile_id),
            install_url_for(&guard, profile_id),
        )
    };
    let status = crate::bot_inbound::status_snapshot_for(profile_id);
    json!({
        "type": "discord_settings",
        "profile_id": profile_id,
        "token_saved": saved,
        "app_id": app_id,
        "install_url": install_url,
        "permissions": crate::discord::PERMISSIONS.iter().map(|(name, _)| *name).collect::<Vec<_>>(),
        "permission_bits": crate::discord::PERMISSION_BITS.to_string(),
        "status": status.get("discord").cloned().unwrap_or(Value::Null),
        "lease": crate::bot_lease::snapshot(profile_id, ConnectorKind::Discord),
        "notifications": notifications,
    })
}

async fn store_secret(profile_id: &str, value: Option<String>) -> Result<(), Value> {
    let pid = profile_id.to_owned();
    let result = tokio::task::spawn_blocking(move || match value {
        Some(value) => crate::profiles::save_profile_secret(&pid, DISCORD_TOKEN_KEY, &value),
        None => crate::profiles::delete_profile_secret(&pid, DISCORD_TOKEN_KEY),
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

/// Handles one `discord_*` command scoped to `profile_id` (or active profile).
pub(crate) async fn remote_command(db: &Arc<Mutex<Database>>, request: &Value) -> Value {
    let endpoints = Endpoints::default();
    let profile_id = match crate::profiles::effective_profile_id(
        &*db.lock().await,
        request.get("profile_id").and_then(Value::as_str),
    ) {
        Ok(id) => id,
        Err(msg) => return error(&msg, "Choose an existing profile and try again."),
    };
    match request["type"].as_str().unwrap_or_default() {
        "discord_settings" => overview(db, &profile_id).await,
        "discord_token_save" => {
            let value = clean_token(request["value"].as_str().unwrap_or_default());
            if !token_shape(&value) {
                return error(
                    "That does not look like a Discord bot token.",
                    "In the Discord developer portal open your app, choose Bot, then Reset Token, and copy that token. The client secret and public key do not work here.",
                );
            }
            if let Err(reply) = store_secret(&profile_id, Some(value)).await {
                return reply;
            }
            crate::discord::remember_app_id_for_profile(&profile_id, None);
            crate::bot_lease::reset(&profile_id, ConnectorKind::Discord);
            crate::bots::mark_config_changed();
            overview(db, &profile_id).await
        }
        "discord_app_id_save" => {
            let value = request["value"]
                .as_str()
                .unwrap_or_default()
                .trim()
                .to_owned();
            if !value.is_empty() && !crate::discord::app_id_shape(&value) {
                return error(
                    "That is not a Discord Application ID.",
                    "In the Discord developer portal open your app, choose General Information, and copy Application ID. It is a long number, not the public key or the token.",
                );
            }
            if let Err(reply) = save_app_id(&*db.lock().await, &profile_id, &value) {
                return reply;
            }
            overview(db, &profile_id).await
        }
        "discord_token_remove" => {
            if let Some(token) = load_profile_discord_token(&profile_id).await {
                crate::bot_lease::release(
                    &crate::bot_inbound::http(),
                    &endpoints.lease_api,
                    &endpoints.home,
                    &profile_id,
                    ConnectorKind::Discord,
                    &token,
                )
                .await;
            }
            if let Err(reply) = store_secret(&profile_id, None).await {
                return reply;
            }
            crate::discord::remember_app_id_for_profile(&profile_id, None);
            crate::bots::mark_config_changed();
            overview(db, &profile_id).await
        }
        "discord_test" => {
            let Some(token) = load_profile_discord_token(&profile_id).await else {
                return error(
                    "No Discord bot token is saved.",
                    "Paste the token from the Bot page of your app in the Discord developer portal.",
                );
            };
            match crate::discord_gateway::test(&endpoints, &token).await {
                Ok(mut result) => {
                    result["type"] = json!("discord_test");
                    result["profile_id"] = json!(profile_id);
                    let token_app = result["app_id"].as_str().unwrap_or_default().to_owned();
                    let guard = db.lock().await;
                    match saved_app_id(&guard, &profile_id) {
                        // Fill the field in from the token, so the install link is right.
                        None if crate::discord::app_id_shape(&token_app) => {
                            let _ = save_app_id(&guard, &profile_id, &token_app);
                        }
                        Some(saved) if !token_app.is_empty() && saved != token_app => {
                            result["ok"] = json!(false);
                            result["warning"] = json!(format!(
                                "The bot token belongs to application {token_app}, but the Application ID field says {saved}. The install link would add a different bot. Paste the Application ID of the app whose token you saved."
                            ));
                        }
                        _ => {}
                    }
                    result
                }
                Err(failure) => error(&failure.message, &failure.recovery),
            }
        }
        "discord_take_over" => {
            crate::bot_lease::request_takeover(&profile_id, ConnectorKind::Discord);
            crate::bots::mark_config_changed();
            overview(db, &profile_id).await
        }
        "discord_notifications_save" => {
            let mut settings =
                crate::discord_notify::load_for_profile(&*db.lock().await, &profile_id);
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
            if let Err(message) =
                crate::discord_notify::save_for_profile(&*db.lock().await, &profile_id, &settings)
            {
                return error(&message, "Try again.");
            }
            overview(db, &profile_id).await
        }
        "discord_notify_test" => {
            let settings = crate::discord_notify::load_for_profile(&*db.lock().await, &profile_id);
            let Some(token) = load_profile_discord_token(&profile_id).await else {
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
                    json!({"type": "discord_notify_test", "profile_id": profile_id, "ok": true, "message": "Test notification sent."})
                }
                Err(text) => json!({"type": "error", "message": text}),
            }
        }
        _ => error("Unknown Discord command.", "Update Noyce."),
    }
}
