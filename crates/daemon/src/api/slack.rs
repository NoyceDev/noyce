//! Slack integration settings and test endpoints.

use super::*;
use crate::slack::{
    SLACK_SECRET_KEY, SlackClient, SlackError, SlackEvent, SlackEventKind, format_event_message,
    is_valid_webhook_url, resolve_channel,
};
use noyce_store::{SlackChannelRef, SlackMode, SlackSettings};

#[derive(Debug, serde::Serialize)]
struct SlackSettingsResponse {
    #[serde(flatten)]
    settings: SlackSettings,
    has_secret: bool,
}

#[derive(Debug, serde::Deserialize)]
pub(super) struct SlackProfileQuery {
    #[serde(default)]
    profile_id: Option<String>,
}

#[derive(Debug, serde::Deserialize)]
pub(super) struct SlackSaveRequest {
    #[serde(default)]
    profile_id: Option<String>,
    #[serde(flatten)]
    settings: SlackSettings,
    /// Optional new bot token or webhook URL; omitted or empty keeps existing secret.
    secret: Option<String>,
}

#[derive(Debug, serde::Deserialize)]
pub(super) struct SlackTestConnectionRequest {
    #[serde(default)]
    profile_id: Option<String>,
    mode: SlackMode,
    /// Optional unsaved secret to test before saving.
    secret: Option<String>,
}

#[derive(Debug, serde::Deserialize)]
pub(super) struct SlackTestMessageRequest {
    #[serde(default)]
    profile_id: Option<String>,
    /// Optional channel override for the test message.
    channel: Option<SlackChannelRef>,
}

type ApiError = (StatusCode, Json<serde_json::Value>);

fn api_error(status: StatusCode, message: &str) -> ApiError {
    (
        status,
        Json(serde_json::json!({ "ok": false, "code": "slack_internal", "message": message })),
    )
}

fn authorize(headers: &HeaderMap, state: &AppState) -> Result<(), ApiError> {
    validate_auth(headers, &state.bearer_token).map_err(|status| {
        api_error(
            status,
            "Noyce could not verify this request, so Slack settings were not changed. Reload the app and try again.",
        )
    })
}

fn secret_store_error(action: &str) -> ApiError {
    api_error(
        StatusCode::INTERNAL_SERVER_ERROR,
        &format!(
            "Noyce could not {action} in your system secret store (Keychain, Credential Manager or Secret Service). Make sure it is available and unlocked, then try again."
        ),
    )
}

fn settings_store_error(action: &str) -> ApiError {
    api_error(
        StatusCode::INTERNAL_SERVER_ERROR,
        &format!(
            "Noyce could not {action} its settings database. Check that the disk has free space and the Noyce data folder is writable, then try again."
        ),
    )
}

async fn resolve_profile(state: &AppState, requested: Option<&str>) -> Result<String, ApiError> {
    let db = state.db.lock().await;
    crate::profiles::effective_profile_id(&db, requested)
        .map_err(|msg| api_error(StatusCode::BAD_REQUEST, &msg))
}

async fn load_stored_secret_for(profile_id: &str) -> Result<Option<String>, ApiError> {
    let pid = profile_id.to_owned();
    tokio::task::spawn_blocking(move || {
        crate::profiles::load_profile_secret_with(
            crate::profiles::integration_secrets(),
            &pid,
            SLACK_SECRET_KEY,
        )
    })
    .await
    .map_err(|_| secret_store_error("read the saved Slack credential"))?
    .map_err(|_| secret_store_error("read the saved Slack credential"))
}

async fn save_stored_secret_for(profile_id: &str, value: String) -> Result<(), ApiError> {
    let pid = profile_id.to_owned();
    tokio::task::spawn_blocking(move || {
        crate::profiles::save_profile_secret_with(
            crate::profiles::integration_secrets(),
            &pid,
            SLACK_SECRET_KEY,
            &value,
        )
    })
    .await
    .map_err(|_| secret_store_error("save the Slack credential"))?
    .map_err(|_| secret_store_error("save the Slack credential"))
}

async fn delete_stored_secret_for(profile_id: &str) -> Result<(), ApiError> {
    let pid = profile_id.to_owned();
    tokio::task::spawn_blocking(move || {
        crate::profiles::delete_profile_secret_with(
            crate::profiles::integration_secrets(),
            &pid,
            SLACK_SECRET_KEY,
        )
    })
    .await
    .map_err(|_| secret_store_error("remove the Slack credential"))?
    .map_err(|_| secret_store_error("remove the Slack credential"))
}

/// Puts back the credential that was saved before a failed change (`None` removes it).
async fn restore_secret_for(profile_id: &str, previous: Option<String>) -> Result<(), ApiError> {
    match previous {
        Some(secret) => save_stored_secret_for(profile_id, secret).await,
        None => delete_stored_secret_for(profile_id).await,
    }
}

/// Checks the secret against the chosen connection method before anything is stored.
fn check_save(
    mode: SlackMode,
    new_secret: Option<&str>,
    stored: Option<&str>,
) -> Result<(), SlackError> {
    let fits = |secret: &str| match mode {
        SlackMode::BotToken => secret.starts_with("xoxb-"),
        SlackMode::Webhook => is_valid_webhook_url(secret, false),
    };
    if let Some(secret) = new_secret {
        return if fits(secret) {
            Ok(())
        } else {
            Err(match mode {
                SlackMode::BotToken => SlackError::InvalidToken,
                SlackMode::Webhook => SlackError::InvalidWebhookUrl,
            })
        };
    }
    match stored {
        Some(secret) if !fits(secret) => Err(SlackError::ModeMismatch),
        _ => Ok(()),
    }
}

fn slack_error_response(err: &SlackError) -> (StatusCode, Json<serde_json::Value>) {
    let status = match err {
        SlackError::RateLimited { .. } => StatusCode::TOO_MANY_REQUESTS,
        SlackError::InvalidToken
        | SlackError::MissingScope { .. }
        | SlackError::ChannelNotFound { .. }
        | SlackError::NotInChannel { .. }
        | SlackError::InvalidWebhookUrl
        | SlackError::ModeMismatch
        | SlackError::MissingChannel => StatusCode::BAD_REQUEST,
        SlackError::Network { .. } | SlackError::ApiError { .. } => StatusCode::BAD_GATEWAY,
    };
    (
        status,
        Json(serde_json::json!({
            "ok": false,
            "code": err.code(),
            "message": err.to_string(),
        })),
    )
}

pub(super) async fn slack_settings_get_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Query(query): Query<SlackProfileQuery>,
) -> Result<impl IntoResponse, ApiError> {
    authorize(&headers, &state)?;
    let profile_id = resolve_profile(&state, query.profile_id.as_deref()).await?;
    let settings = {
        let db = state.db.lock().await;
        db.get_slack_settings_for_profile(&profile_id)
            .map_err(|_| settings_store_error("read"))?
    };
    let has_secret = load_stored_secret_for(&profile_id).await?.is_some();
    Ok(Json(SlackSettingsResponse {
        settings,
        has_secret,
    }))
}

pub(super) async fn slack_settings_post_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(req): Json<SlackSaveRequest>,
) -> Result<impl IntoResponse, ApiError> {
    authorize(&headers, &state)?;
    let profile_id = resolve_profile(&state, req.profile_id.as_deref()).await?;
    let new_secret = req
        .secret
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let stored = load_stored_secret_for(&profile_id).await?;
    if let Err(err) = check_save(req.settings.mode, new_secret.as_deref(), stored.as_deref()) {
        return Err(slack_error_response(&err));
    }
    // The credential is written first: if that fails nothing has changed. If the settings
    // then fail, the previous credential goes back so the two stay paired.
    let changed_secret = new_secret.is_some();
    if let Some(secret) = new_secret {
        save_stored_secret_for(&profile_id, secret).await?;
    }
    let saved = {
        let db = state.db.lock().await;
        db.save_slack_settings_for_profile(&profile_id, &req.settings)
    };
    if saved.is_err() {
        if changed_secret && restore_secret_for(&profile_id, stored).await.is_err() {
            tracing::warn!(
                "Slack settings save failed and the previous credential could not be restored"
            );
            return Err(api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Noyce saved the new Slack credential but could not save the Slack settings, and could not put the previous credential back. Check that the disk has free space and the Noyce data folder is writable, then save the Slack settings again.",
            ));
        }
        return Err(settings_store_error("save"));
    }
    let has_secret = load_stored_secret_for(&profile_id).await?.is_some();
    Ok(Json(SlackSettingsResponse {
        settings: req.settings,
        has_secret,
    }))
}

pub(super) async fn slack_settings_delete_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Query(query): Query<SlackProfileQuery>,
) -> Result<impl IntoResponse, ApiError> {
    authorize(&headers, &state)?;
    let profile_id = resolve_profile(&state, query.profile_id.as_deref()).await?;
    delete_stored_secret_for(&profile_id).await?;
    {
        let db = state.db.lock().await;
        db.clear_slack_settings_for_profile(&profile_id)
            .map_err(|_| settings_store_error("clear"))?;
    }
    Ok(Json(SlackSettingsResponse {
        settings: SlackSettings::default(),
        has_secret: false,
    }))
}

pub(super) async fn slack_test_connection_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(req): Json<SlackTestConnectionRequest>,
) -> Result<axum::response::Response, ApiError> {
    authorize(&headers, &state)?;
    let profile_id = resolve_profile(&state, req.profile_id.as_deref()).await?;
    let secret = match req
        .secret
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(s) => s.to_owned(),
        None => match load_stored_secret_for(&profile_id).await? {
            Some(s) => s,
            None => {
                let err = match req.mode {
                    SlackMode::BotToken => SlackError::InvalidToken,
                    SlackMode::Webhook => SlackError::InvalidWebhookUrl,
                };
                return Ok(slack_error_response(&err).into_response());
            }
        },
    };
    let client = SlackClient::default();
    match client.test_connection(req.mode, &secret).await {
        Ok(info) => Ok(Json(serde_json::json!({
            "ok": true,
            "workspace_name": info.workspace_name,
            "bot_user": info.bot_user,
        }))
        .into_response()),
        Err(err) => Ok(slack_error_response(&err).into_response()),
    }
}

pub(super) async fn slack_channels_get_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Query(query): Query<SlackProfileQuery>,
) -> Result<axum::response::Response, ApiError> {
    authorize(&headers, &state)?;
    let profile_id = resolve_profile(&state, query.profile_id.as_deref()).await?;
    let Some(secret) = load_stored_secret_for(&profile_id).await? else {
        return Ok(slack_error_response(&SlackError::InvalidToken).into_response());
    };
    let client = SlackClient::default();
    match client.list_channels(&secret).await {
        Ok(list) => Ok(Json(serde_json::json!({
            "channels": list.channels,
            "note": list.note,
        }))
        .into_response()),
        Err(err) => Ok(slack_error_response(&err).into_response()),
    }
}

pub(super) async fn slack_test_message_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(req): Json<SlackTestMessageRequest>,
) -> Result<axum::response::Response, ApiError> {
    authorize(&headers, &state)?;
    let profile_id = resolve_profile(&state, req.profile_id.as_deref()).await?;
    let settings = {
        let db = state.db.lock().await;
        db.get_slack_settings_for_profile(&profile_id)
            .map_err(|_| settings_store_error("read"))?
    };
    let Some(secret) = load_stored_secret_for(&profile_id).await? else {
        let err = match settings.mode {
            SlackMode::BotToken => SlackError::InvalidToken,
            SlackMode::Webhook => SlackError::InvalidWebhookUrl,
        };
        return Ok(slack_error_response(&err).into_response());
    };
    let channel = req
        .channel
        .as_ref()
        .or_else(|| resolve_channel(&settings, None));
    let text = format_event_message(&SlackEvent {
        kind: SlackEventKind::TestMessage,
        project_name: "Noyce".to_owned(),
        project_key: None,
        agent_name: "Settings".to_owned(),
        summary: Some("Slack notifications are connected.".to_owned()),
        link_url: None,
    });
    let client = SlackClient::default();
    match client
        .post_message(settings.mode, &secret, channel, &text)
        .await
    {
        Ok(()) => Ok(Json(serde_json::json!({ "ok": true })).into_response()),
        Err(err) => Ok(slack_error_response(&err).into_response()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOOK: &str = "https://hooks.slack.com/services/T1/B2/abc";

    #[test]
    fn save_rejects_secrets_that_do_not_fit_the_mode() {
        assert_eq!(
            check_save(SlackMode::BotToken, Some(HOOK), None),
            Err(SlackError::InvalidToken)
        );
        assert_eq!(
            check_save(SlackMode::Webhook, Some("xoxb-1"), None),
            Err(SlackError::InvalidWebhookUrl)
        );
        assert_eq!(check_save(SlackMode::Webhook, Some(HOOK), None), Ok(()));
        assert_eq!(
            check_save(SlackMode::BotToken, Some("xoxb-1"), None),
            Ok(())
        );
    }

    #[test]
    fn switching_mode_without_a_new_secret_is_rejected() {
        assert_eq!(
            check_save(SlackMode::Webhook, None, Some("xoxb-1")),
            Err(SlackError::ModeMismatch)
        );
        assert_eq!(
            check_save(SlackMode::BotToken, None, Some("xoxb-1")),
            Ok(())
        );
        assert_eq!(check_save(SlackMode::Webhook, None, None), Ok(()));
    }

    use crate::profiles::test_secrets::{STORE, fail_pref_writes, state_with_profile};
    use noyce_core::profiles::secret_key;

    fn save(profile: &str, secret: Option<&str>) -> SlackSaveRequest {
        SlackSaveRequest {
            profile_id: Some(profile.into()),
            settings: SlackSettings {
                enabled: true,
                mode: SlackMode::BotToken,
                ..SlackSettings::default()
            },
            secret: secret.map(str::to_owned),
        }
    }

    #[tokio::test]
    async fn a_failed_settings_save_restores_the_previous_credential() {
        let dir = tempfile::tempdir().expect("dir");
        let (state, headers) = state_with_profile(dir.path(), "slack-roll");
        slack_settings_post_handler(
            headers.clone(),
            State(state.clone()),
            Json(save("slack-roll", Some("xoxb-old"))),
        )
        .await
        .map(|_| ())
        .expect("seed");
        fail_pref_writes(dir.path(), "slack-roll");
        let failed = slack_settings_post_handler(
            headers.clone(),
            State(state.clone()),
            Json(save("slack-roll", Some("xoxb-new"))),
        )
        .await;
        assert!(failed.is_err());
        assert_eq!(
            STORE
                .get(&secret_key("slack-roll", SLACK_SECRET_KEY))
                .as_deref(),
            Some("xoxb-old")
        );
    }

    #[tokio::test]
    async fn a_failed_credential_save_leaves_the_settings_unchanged() {
        let dir = tempfile::tempdir().expect("dir");
        let (state, headers) = state_with_profile(dir.path(), "slack-sfail");
        STORE.fail_saves("slack-sfail", true);
        let failed = slack_settings_post_handler(
            headers.clone(),
            State(state.clone()),
            Json(save("slack-sfail", Some("xoxb-new"))),
        )
        .await;
        assert!(failed.is_err());
        let settings = state
            .db
            .lock()
            .await
            .get_slack_settings_for_profile("slack-sfail")
            .expect("settings");
        assert!(!settings.enabled);
    }
}
