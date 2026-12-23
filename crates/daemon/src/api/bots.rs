//! Bot setup: credentials kept in the system secret store, and connection tests that talk to
//! the real service.

use super::*;
use crate::bot_inbound::{
    DISCORD_TOKEN_KEY, Endpoints, GITHUB_TOKEN_KEY, LINEAR_KEY, SLACK_APP_TOKEN_KEY,
};
use crate::bots::ConnectorKind;
use axum::body::Bytes;
use axum::extract::{Path as AxumPath, Query};
use noyce_core::profiles::DEFAULT_PROFILE_ID;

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

async fn resolve_profile(
    db: &Arc<tokio::sync::Mutex<noyce_store::Database>>,
    requested: Option<&str>,
) -> Result<String, BotError> {
    let guard = db.lock().await;
    crate::profiles::effective_profile_id(&guard, requested)
        .map_err(|msg| fail(StatusCode::NOT_FOUND, &msg, "Choose an existing profile."))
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

async fn stored_for_profile(profile_id: &str, name: &'static str) -> bool {
    let pid = profile_id.to_owned();
    tokio::task::spawn_blocking(move || crate::profiles::load_profile_secret(&pid, name))
        .await
        .ok()
        .and_then(Result::ok)
        .flatten()
        .is_some_and(|value| !value.trim().is_empty())
}

#[derive(Debug, Default, serde::Deserialize)]
pub(super) struct SetupQuery {
    #[serde(default)]
    profile_id: Option<String>,
    /// Slack's own screen: it does not wait for the GitHub CLI to say whether it is signed in.
    #[serde(default)]
    slack: bool,
}

#[derive(Debug, serde::Deserialize)]
pub(super) struct SecretBody {
    name: String,
    /// Empty removes the saved value.
    #[serde(default)]
    value: String,
    #[serde(default)]
    profile_id: Option<String>,
}

/// `POST /api/v1/bots/secret`: saves or removes a profile-scoped bot credential.
pub(super) async fn bot_secret_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(body): Json<SecretBody>,
) -> Result<Json<Value>, BotError> {
    authorize(&headers, &state)?;
    let profile_id = resolve_profile(&state.db, body.profile_id.as_deref()).await?;
    let key = secret_name(&body.name).ok_or_else(|| {
        fail(
            StatusCode::BAD_REQUEST,
            "Unknown credential.",
            "Reload the app and try again.",
        )
    })?;
    let mut value = body.value.trim().to_owned();
    if body.name == "discord" {
        value = crate::discord_settings::clean_token(&value);
        if !value.is_empty() && !crate::discord_settings::token_shape(&value) {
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
    let pid = profile_id.clone();
    let result = tokio::task::spawn_blocking(move || {
        if value.is_empty() {
            crate::profiles::delete_profile_secret(&pid, key)
        } else {
            crate::profiles::save_profile_secret(&pid, key, &value)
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
        crate::discord::remember_app_id_for_profile(&profile_id, None);
        crate::bot_lease::reset(&profile_id, ConnectorKind::Discord);
    }
    crate::bots::mark_config_changed();
    Ok(Json(json!({
        "ok": true,
        "profile_id": profile_id,
        "saved": !body.value.trim().is_empty(),
    })))
}

/// `GET /api/v1/bots/setup`: what each source has for a profile, without revealing any value.
pub(super) async fn bot_setup_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Query(query): Query<SetupQuery>,
) -> Result<Json<Value>, BotError> {
    authorize(&headers, &state)?;
    let (profile_id, slack_settings, profiles, lease, discord_install_url) = {
        let guard = state.db.lock().await;
        let profile_id = crate::profiles::effective_profile_id(&guard, query.profile_id.as_deref())
            .map_err(|msg| fail(StatusCode::NOT_FOUND, &msg, "Choose an existing profile."))?;
        let slack_settings = guard.get_slack_settings_for_profile(&profile_id).ok();
        let profiles: Vec<Value> = guard
            .generic_cli_profiles()
            .unwrap_or_default()
            .into_iter()
            .map(|row| json!({"id": row["id"], "name": row["name"]}))
            .collect();
        let lease =
            crate::bot_lease::profile_snapshot(&guard, &noyce_platform::noyce_home(), &profile_id);
        let discord_install_url = crate::discord_settings::install_url_for(&guard, &profile_id);
        (
            profile_id,
            slack_settings,
            profiles,
            lease,
            discord_install_url,
        )
    };
    let is_default = profile_id == DEFAULT_PROFILE_ID;
    let bot_token_mode =
        slack_settings.is_some_and(|settings| settings.mode == noyce_store::SlackMode::BotToken);
    Ok(Json(json!({
        "profile_id": profile_id,
        "slack": {
            "app_token_saved": stored_for_profile(&profile_id, SLACK_APP_TOKEN_KEY).await,
            "bot_token_saved": bot_token_mode && stored_for_profile(&profile_id, crate::slack::SLACK_SECRET_KEY).await,
            "scopes": crate::slack_socket::BOT_SCOPES,
            "name_scope": crate::slack_socket::NAME_SCOPE,
            "events": crate::slack_socket::BOT_EVENTS,
            "manifest": crate::slack_socket::app_manifest(),
        },
        "github": {
            "token_saved": stored_for_profile(&profile_id, GITHUB_TOKEN_KEY).await,
            "gh_signed_in": if query.slack {
                Value::Null
            } else {
                json!(is_default && crate::github_bot::gh_cli_token().await.is_some())
            },
        },
        "discord": {
            "token_saved": stored_for_profile(&profile_id, DISCORD_TOKEN_KEY).await,
            "install_url": discord_install_url,
            "permissions": crate::discord::PERMISSIONS.iter().map(|(name, _)| *name).collect::<Vec<_>>(),
        },
        "linear": {
            "key_saved": stored_for_profile(&profile_id, LINEAR_KEY).await,
            "env_key": is_default && std::env::var("LINEAR_API_KEY").is_ok_and(|key| !key.trim().is_empty()),
        },
        "profiles": profiles,
        "status": crate::bot_inbound::status_snapshot_for(&profile_id),
        "lease": lease,
    })))
}

#[derive(Debug, serde::Deserialize)]
pub(super) struct TestBody {
    kind: String,
    /// Repositories (GitHub) or team keys (Linear) to check.
    #[serde(default)]
    places: Vec<String>,
    #[serde(default)]
    profile_id: Option<String>,
    /// Slack: check only the app-level token, so a bad bot token is not blamed on it.
    #[serde(default)]
    app_only: bool,
}

/// `POST /api/v1/bots/test`: proves the profile's connection against the real service.
pub(super) async fn bot_test_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(body): Json<TestBody>,
) -> Result<Json<Value>, BotError> {
    authorize(&headers, &state)?;
    let profile_id = resolve_profile(&state.db, body.profile_id.as_deref()).await?;
    let creds = crate::bot_inbound::load_creds_for_profile(&state.db, &profile_id).await;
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
    let mut result = match body.kind.as_str() {
        "slack" => {
            let Some(app) = creds.slack_app.as_deref() else {
                return Err(fail(
                    StatusCode::OK,
                    "No app-level token is saved.",
                    "Create an app-level token with the connections:write scope on your Slack app's Basic Information page, paste it, and save.",
                ));
            };
            let bot = creds.slack_bot.as_deref().filter(|_| !body.app_only);
            crate::slack_socket::test(&endpoints, app, bot)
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
    result["profile_id"] = json!(profile_id);
    Ok(Json(result))
}

#[derive(Debug, Default, serde::Deserialize)]
struct TakeoverBody {
    #[serde(default)]
    kind: Option<String>,
}

/// `GET /api/v1/profiles/{id}/bots/lease`: returns per-connector bot lease status for `{id}`.
pub(super) async fn bot_lease_status_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<Value>, BotError> {
    authorize(&headers, &state)?;
    let guard = state.db.lock().await;
    if guard
        .get_profile(&id)
        .map_err(|e| {
            fail(
                StatusCode::INTERNAL_SERVER_ERROR,
                &e.to_string(),
                "Try again.",
            )
        })?
        .is_none()
    {
        return Err(fail(
            StatusCode::NOT_FOUND,
            &format!("Profile '{id}' was not found."),
            "Choose an existing profile.",
        ));
    }
    let lease = crate::bot_lease::profile_snapshot(&guard, &noyce_platform::noyce_home(), &id);
    Ok(Json(json!({
        "ok": true,
        "profile_id": id,
        "lease": lease,
    })))
}

/// `POST /api/v1/profiles/{id}/bots/takeover`: requests lease takeover on this host for `{id}`.
pub(super) async fn bot_takeover_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
    body: Bytes,
) -> Result<Json<Value>, BotError> {
    authorize(&headers, &state)?;
    let parsed: TakeoverBody = if body.iter().all(|b| b.is_ascii_whitespace()) {
        TakeoverBody::default()
    } else {
        serde_json::from_slice(&body).map_err(|_| {
            fail(
                StatusCode::BAD_REQUEST,
                "Invalid takeover request body.",
                "Send empty JSON `{}` or `{ \"kind\": \"slack|discord|github|linear\" }`.",
            )
        })?
    };
    let kind = match parsed
        .kind
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(raw) => match crate::bots::parse_kind(raw) {
            Some(k) => Some(k),
            None => {
                return Err(fail(
                    StatusCode::BAD_REQUEST,
                    "Unsupported connector kind.",
                    "Use slack, discord, github, or linear.",
                ));
            }
        },
        None => None,
    };

    let guard = state.db.lock().await;
    if guard
        .get_profile(&id)
        .map_err(|e| {
            fail(
                StatusCode::INTERNAL_SERVER_ERROR,
                &e.to_string(),
                "Try again.",
            )
        })?
        .is_none()
    {
        return Err(fail(
            StatusCode::NOT_FOUND,
            &format!("Profile '{id}' was not found."),
            "Choose an existing profile.",
        ));
    }
    crate::bot_lease::request_profile_takeover(&id, kind);
    crate::bots::mark_config_changed();
    let lease = crate::bot_lease::profile_snapshot(&guard, &noyce_platform::noyce_home(), &id);
    Ok(Json(json!({
        "ok": true,
        "profile_id": id,
        "lease": lease,
    })))
}
