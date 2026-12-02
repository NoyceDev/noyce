//! Slack integration settings and test endpoints.

use super::*;
use crate::slack::{
    SLACK_SECRET_KEY, SlackClient, SlackError, SlackEvent, SlackEventKind, format_event_message,
    resolve_channel,
};
use gnomcode_store::{SlackChannelRef, SlackMode, SlackSettings};

#[derive(Debug, serde::Serialize)]
struct SlackSettingsResponse {
    #[serde(flatten)]
    settings: SlackSettings,
    has_secret: bool,
}

#[derive(Debug, serde::Deserialize)]
pub(super) struct SlackSaveRequest {
    #[serde(flatten)]
    settings: SlackSettings,
    /// Optional new bot token or webhook URL; omitted or empty keeps existing secret.
    secret: Option<String>,
}

#[derive(Debug, serde::Deserialize)]
pub(super) struct SlackTestConnectionRequest {
    mode: SlackMode,
    /// Optional unsaved secret to test before saving.
    secret: Option<String>,
}

#[derive(Debug, serde::Deserialize)]
pub(super) struct SlackTestMessageRequest {
    /// Optional channel override for the test message.
    channel: Option<SlackChannelRef>,
}

async fn load_stored_secret() -> Result<Option<String>, StatusCode> {
    tokio::task::spawn_blocking(|| gnomcode_platform::secrets::load_secret(SLACK_SECRET_KEY))
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
}

async fn save_stored_secret(value: String) -> Result<(), StatusCode> {
    tokio::task::spawn_blocking(move || {
        gnomcode_platform::secrets::save_secret(SLACK_SECRET_KEY, &value)
    })
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
}

async fn delete_stored_secret() -> Result<(), StatusCode> {
    tokio::task::spawn_blocking(|| gnomcode_platform::secrets::delete_secret(SLACK_SECRET_KEY))
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
}

fn slack_error_response(err: &SlackError) -> (StatusCode, Json<serde_json::Value>) {
    let status = match err {
        SlackError::RateLimited { .. } => StatusCode::TOO_MANY_REQUESTS,
        SlackError::InvalidToken
        | SlackError::MissingScope { .. }
        | SlackError::ChannelNotFound { .. }
        | SlackError::NotInChannel { .. }
        | SlackError::InvalidWebhookUrl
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
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let settings = {
        let db = state.db.lock().await;
        db.get_slack_settings()
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    };
    let has_secret = load_stored_secret().await?.is_some();
    Ok(Json(SlackSettingsResponse {
        settings,
        has_secret,
    }))
}

pub(super) async fn slack_settings_post_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(req): Json<SlackSaveRequest>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    if let Some(secret) = req
        .secret
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        save_stored_secret(secret.to_owned()).await?;
    }
    {
        let db = state.db.lock().await;
        db.save_slack_settings(&req.settings)
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    }
    let has_secret = load_stored_secret().await?.is_some();
    Ok(Json(SlackSettingsResponse {
        settings: req.settings,
        has_secret,
    }))
}

pub(super) async fn slack_settings_delete_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    delete_stored_secret().await?;
    {
        let db = state.db.lock().await;
        db.clear_slack_settings()
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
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
) -> Result<axum::response::Response, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let secret = match req
        .secret
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(s) => s.to_owned(),
        None => match load_stored_secret().await? {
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
) -> Result<axum::response::Response, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let Some(secret) = load_stored_secret().await? else {
        return Ok(slack_error_response(&SlackError::InvalidToken).into_response());
    };
    let client = SlackClient::default();
    match client.list_channels(&secret).await {
        Ok(channels) => Ok(Json(serde_json::json!({ "channels": channels })).into_response()),
        Err(err) => Ok(slack_error_response(&err).into_response()),
    }
}

pub(super) async fn slack_test_message_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(req): Json<SlackTestMessageRequest>,
) -> Result<axum::response::Response, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let settings = {
        let db = state.db.lock().await;
        db.get_slack_settings()
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    };
    let Some(secret) = load_stored_secret().await? else {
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
        project_name: "Gnomcode".to_owned(),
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
