//! Bot setup: credentials kept in the system secret store, and connection tests that talk to
//! the real service.

use super::*;
use crate::bot_inbound::{
    DISCORD_TOKEN_KEY, Endpoints, GITHUB_TOKEN_KEY, LINEAR_KEY, SLACK_APP_TOKEN_KEY,
};

type BotError = (StatusCode, Json<Value>);

fn fail(status: StatusCode, message: &str, recovery: &str) -> BotError {
    (
        status,
        Json(json!({"ok": false, "message": message, "recovery": recovery})),
    )
}

fn authorize(headers: &HeaderMap, state: &AppState) -> Result<(), BotError> {
    validate_auth(headers, &state.bearer_token).map_err(|status| {
        fail(
            status,
            "Noyce could not verify this request, so nothing was changed.",
            "Reload the app and try again.",
        )
    })
}

fn secret_name(name: &str) -> Option<&'static str> {
    match name {
        "slack_app" => Some(SLACK_APP_TOKEN_KEY),
        "github" => Some(GITHUB_TOKEN_KEY),
        "linear" => Some(LINEAR_KEY),
        "discord" => Some(DISCORD_TOKEN_KEY),
        _ => None,
    }
}

async fn stored(name: &'static str) -> bool {
    tokio::task::spawn_blocking(move || noyce_platform::secrets::load_secret(name))
        .await
        .ok()
        .and_then(Result::ok)
        .flatten()
        .is_some_and(|value| !value.trim().is_empty())
}

#[derive(Debug, serde::Deserialize)]
pub(super) struct SecretBody {
    name: String,
    /// Empty removes the saved value.
    #[serde(default)]
    value: String,
}

/// `POST /api/v1/bots/secret`: saves or removes a bot credential.
pub(super) async fn bot_secret_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(body): Json<SecretBody>,
) -> Result<Json<Value>, BotError> {
    authorize(&headers, &state)?;
    let key = secret_name(&body.name).ok_or_else(|| {
        fail(
            StatusCode::BAD_REQUEST,
            "Unknown credential.",
            "Reload the app and try again.",
        )
    })?;
    let mut value = body.value.trim().to_owned();
    if body.name == "discord" {
        value = value.trim_start_matches("Bot ").trim().to_owned();
        if !value.is_empty() && !discord_token_shape(&value) {
            return Err(fail(
                StatusCode::BAD_REQUEST,
                "That does not look like a Discord bot token.",
                "In the Discord developer portal open your app, choose Bot, then Reset Token, and copy that token. The client secret and public key do not work here.",
            ));
        }
    }
    if body.name == "slack_app" && !value.is_empty() && !value.starts_with("xapp-") {
        return Err(fail(
            StatusCode::BAD_REQUEST,
            "That is not an app-level token.",
            "App-level tokens start with xapp-. Create one with the connections:write scope on your Slack app's Basic Information page.",
        ));
    }
    let result = tokio::task::spawn_blocking(move || {
        if value.is_empty() {
            noyce_platform::secrets::delete_secret(key)
        } else {
            noyce_platform::secrets::save_secret(key, &value)
        }
    })
    .await;
    if !matches!(result, Ok(Ok(()))) {
        return Err(fail(
            StatusCode::INTERNAL_SERVER_ERROR,
            "The system secret store did not accept the credential.",
            "Unlock your system keychain or credential manager, then save again.",
        ));
    }
    if body.name == "discord" {
        // A new or removed token may belong to another app; the link is learned again.
        crate::discord::remember_app_id(None);
    }
    crate::bots::mark_config_changed();
    Ok(Json(
        json!({"ok": true, "saved": !body.value.trim().is_empty()}),
    ))
}

/// Three dot-separated parts with no spaces, the shape every Discord bot token has.
fn discord_token_shape(value: &str) -> bool {
    let parts: Vec<&str> = value.split('.').collect();
    parts.len() == 3
        && parts.iter().all(|part| {
            !part.is_empty()
                && part
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        })
}

/// `GET /api/v1/bots/setup`: what each source has, without revealing any value.
pub(super) async fn bot_setup_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
) -> Result<Json<Value>, BotError> {
    authorize(&headers, &state)?;
    let slack_settings = state.db.lock().await.get_slack_settings().ok();
    let bot_token_mode =
        slack_settings.is_some_and(|settings| settings.mode == noyce_store::SlackMode::BotToken);
    let profiles: Vec<Value> = state
        .db
        .lock()
        .await
        .generic_cli_profiles()
        .unwrap_or_default()
        .into_iter()
        .map(|row| json!({"id": row["id"], "name": row["name"]}))
        .collect();
    Ok(Json(json!({
        "slack": {
            "app_token_saved": stored(SLACK_APP_TOKEN_KEY).await,
            "bot_token_saved": bot_token_mode && stored(crate::slack::SLACK_SECRET_KEY).await,
            "scopes": crate::slack_socket::BOT_SCOPES,
            "name_scope": crate::slack_socket::NAME_SCOPE,
            "events": crate::slack_socket::BOT_EVENTS,
        },
        "github": {
            "token_saved": stored(GITHUB_TOKEN_KEY).await,
            "gh_signed_in": crate::github_bot::gh_cli_token().await.is_some(),
        },
        "discord": {
            "token_saved": stored(DISCORD_TOKEN_KEY).await,
            "install_url": crate::discord::known_app_id().map(|id| crate::discord::install_url(&id)),
            "permissions": crate::discord::PERMISSIONS.iter().map(|(name, _)| *name).collect::<Vec<_>>(),
        },
        "linear": {
            "key_saved": stored(LINEAR_KEY).await,
            "env_key": std::env::var("LINEAR_API_KEY").is_ok_and(|key| !key.trim().is_empty()),
        },
        "profiles": profiles,
        "status": crate::bot_inbound::status_snapshot(),
    })))
}

#[derive(Debug, serde::Deserialize)]
pub(super) struct TestBody {
    kind: String,
    /// Repositories (GitHub) or team keys (Linear) to check.
    #[serde(default)]
    places: Vec<String>,
}

/// `POST /api/v1/bots/test`: proves the connection against the real service.
pub(super) async fn bot_test_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(body): Json<TestBody>,
) -> Result<Json<Value>, BotError> {
    authorize(&headers, &state)?;
    let creds = crate::bot_inbound::load_creds(&state.db).await;
    let endpoints = Endpoints::default();
    let split = |error: String| {
        let (message, recovery) = error
            .split_once('|')
            .map_or((error.clone(), String::new()), |(m, r)| {
                (m.to_owned(), r.to_owned())
            });
        fail(StatusCode::OK, &message, &recovery)
    };
    let places: Vec<String> = body
        .places
        .iter()
        .map(|place| place.trim().to_owned())
        .filter(|place| !place.is_empty())
        .collect();
    let result = match body.kind.as_str() {
        "slack" => {
            let Some(app) = creds.slack_app.as_deref() else {
                return Err(fail(
                    StatusCode::OK,
                    "No app-level token is saved.",
                    "Create an app-level token with the connections:write scope on your Slack app's Basic Information page, paste it, and save.",
                ));
            };
            crate::slack_socket::test(&endpoints, app, creds.slack_bot.as_deref())
                .await
                .map_err(|error| fail(StatusCode::OK, &error.message, &error.recovery))?
        }
        "github" => {
            let Some(token) = creds.github.as_deref() else {
                return Err(fail(
                    StatusCode::OK,
                    "Noyce has no GitHub sign-in.",
                    "Run gh auth login in a terminal, or paste a token with repo access, then choose Test.",
                ));
            };
            crate::github_bot::test(&endpoints, token, &places)
                .await
                .map_err(split)?
        }
        "discord" => {
            let Some(token) = creds.discord.as_deref() else {
                return Err(fail(
                    StatusCode::OK,
                    "No Discord bot token is saved.",
                    "In the Discord developer portal open your app, choose Bot, then Reset Token, and paste the token in Settings, Discord.",
                ));
            };
            crate::discord_gateway::test(&endpoints, token)
                .await
                .map_err(|error| fail(StatusCode::OK, &error.message, &error.recovery))?
        }
        "linear" => {
            let Some(key) = creds.linear.as_deref() else {
                return Err(fail(
                    StatusCode::OK,
                    "Noyce has no Linear API key.",
                    "Create a personal API key in Linear, Settings, Security and access, paste it, and save.",
                ));
            };
            crate::linear_bot::test(&endpoints, key, &places)
                .await
                .map_err(split)?
        }
        _ => {
            return Err(fail(
                StatusCode::BAD_REQUEST,
                "Unknown source.",
                "Reload the app and try again.",
            ));
        }
    };
    Ok(Json(result))
}
