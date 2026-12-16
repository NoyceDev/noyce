//! Profile and notification settings handlers.

use super::*;

pub(super) async fn user_get_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let db = state.db.lock().await;
    let profile = db
        .get_user_profile()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(profile))
}

pub(super) async fn user_post_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(profile): Json<UserProfile>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let db = state.db.lock().await;
    db.update_user_profile(&profile)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(profile))
}

pub(super) async fn notification_settings_get_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let db = state.db.lock().await;
    let settings = db
        .get_notification_settings()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(settings))
}

pub(super) async fn notification_settings_post_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(settings): Json<noyce_core::notifications::NotificationSettings>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let settings = settings.sanitized();
    let db = state.db.lock().await;
    db.save_notification_settings(&settings)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(settings))
}

#[derive(serde::Deserialize)]
pub(super) struct ProfileQuery {
    #[serde(default)]
    profile_id: Option<String>,
}

#[derive(serde::Deserialize)]
pub(super) struct BitbucketSettingsPayload {
    #[serde(default)]
    profile_id: Option<String>,
    #[serde(default)]
    workspace: String,
    #[serde(default)]
    username: String,
    #[serde(default)]
    token: String,
    #[serde(default)]
    clear: bool,
}

pub(super) async fn bitbucket_settings_get_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Query(query): Query<ProfileQuery>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let pid = {
        let db = state.db.lock().await;
        crate::profiles::effective_profile_id(&db, query.profile_id.as_deref())
            .map_err(|_| StatusCode::BAD_REQUEST)?
    };
    Ok(Json(crate::forge::bitbucket_config_status_for_profile(
        &pid,
    )))
}

pub(super) async fn bitbucket_settings_post_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(payload): Json<BitbucketSettingsPayload>,
) -> Result<impl IntoResponse, (StatusCode, Json<serde_json::Value>)> {
    validate_auth(&headers, &state.bearer_token)
        .map_err(|s| (s, Json(json!({ "error": "Unauthorized." }))))?;
    let pid = {
        let db = state.db.lock().await;
        crate::profiles::effective_profile_id(&db, payload.profile_id.as_deref())
            .map_err(|e| (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))))?
    };
    let result = if payload.clear {
        crate::forge::clear_bitbucket_config_for_profile(&pid)
    } else {
        crate::forge::save_bitbucket_config_for_profile(
            &pid,
            &payload.workspace,
            &payload.username,
            &payload.token,
        )
    };
    match result {
        Ok(status) => Ok(Json(status)),
        Err(err) => Err((
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": err.to_string() })),
        )),
    }
}

pub(super) async fn bitbucket_settings_test_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(payload): Json<BitbucketSettingsPayload>,
) -> Result<impl IntoResponse, (StatusCode, Json<serde_json::Value>)> {
    validate_auth(&headers, &state.bearer_token)
        .map_err(|s| (s, Json(json!({ "error": "Unauthorized." }))))?;
    let pid = {
        let db = state.db.lock().await;
        crate::profiles::effective_profile_id(&db, payload.profile_id.as_deref()).map_err(|e| {
            (
                StatusCode::BAD_REQUEST,
                Json(json!({ "ok": false, "error": e })),
            )
        })?
    };
    let saved = crate::forge::load_saved_bitbucket_config_for_profile(&pid);
    let workspace = if payload.workspace.trim().is_empty() {
        saved
            .as_ref()
            .map(|c| c.workspace.clone())
            .unwrap_or_default()
    } else {
        payload.workspace.trim().to_owned()
    };
    let username = if payload.username.trim().is_empty() {
        saved
            .as_ref()
            .map(|c| c.username.clone())
            .unwrap_or_default()
    } else {
        payload.username.trim().to_owned()
    };
    let token = if payload.token.trim().is_empty() {
        saved.map(|c| c.token).unwrap_or_default()
    } else {
        payload.token.trim().to_owned()
    };
    match crate::forge::test_bitbucket_connection(
        crate::forge::BITBUCKET_API_BASE,
        &workspace,
        &username,
        &token,
    )
    .await
    {
        Ok(res) => Ok(Json(res)),
        Err(err) => Err((
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": err.to_string() })),
        )),
    }
}

#[derive(serde::Deserialize)]
pub(super) struct GitLabSettingsPayload {
    #[serde(default)]
    profile_id: Option<String>,
    #[serde(default)]
    host: String,
    #[serde(default)]
    token: String,
    #[serde(default)]
    clear: bool,
}

pub(super) async fn gitlab_settings_get_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Query(query): Query<ProfileQuery>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let pid = {
        let db = state.db.lock().await;
        crate::profiles::effective_profile_id(&db, query.profile_id.as_deref())
            .map_err(|_| StatusCode::BAD_REQUEST)?
    };
    let status = crate::forge::gitlab_config_status_for_profile(&pid);
    Ok(Json(status))
}

pub(super) async fn gitlab_settings_post_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(payload): Json<GitLabSettingsPayload>,
) -> Result<impl IntoResponse, (StatusCode, Json<serde_json::Value>)> {
    validate_auth(&headers, &state.bearer_token)
        .map_err(|s| (s, Json(json!({ "error": "Unauthorized." }))))?;
    let pid = {
        let db = state.db.lock().await;
        crate::profiles::effective_profile_id(&db, payload.profile_id.as_deref())
            .map_err(|e| (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))))?
    };
    let result = if payload.clear {
        crate::forge::clear_gitlab_config_for_profile(&pid)
    } else {
        crate::forge::save_gitlab_config_for_profile(&pid, &payload.host, &payload.token)
    };
    match result {
        Ok(status) => Ok(Json(status)),
        Err(err) => Err((
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": err.to_string() })),
        )),
    }
}

pub(super) async fn gitlab_settings_test_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(payload): Json<GitLabSettingsPayload>,
) -> Result<impl IntoResponse, (StatusCode, Json<serde_json::Value>)> {
    validate_auth(&headers, &state.bearer_token)
        .map_err(|s| (s, Json(json!({ "error": "Unauthorized." }))))?;
    let pid = {
        let db = state.db.lock().await;
        crate::profiles::effective_profile_id(&db, payload.profile_id.as_deref()).map_err(|e| {
            (
                StatusCode::BAD_REQUEST,
                Json(json!({ "ok": false, "error": e })),
            )
        })?
    };
    let saved = crate::forge::load_saved_gitlab_config_for_profile(&pid);
    let (host, token) =
        crate::forge::resolve_test_credentials(saved.as_ref(), &payload.host, &payload.token)
            .map_err(|err| {
                (
                    StatusCode::BAD_REQUEST,
                    Json(json!({ "ok": false, "error": err.to_string() })),
                )
            })?;
    let api_base = crate::forge::api_base_for_host(&host);
    match crate::forge::test_gitlab_connection(&api_base, &host, &token).await {
        Ok(res) => Ok(Json(res)),
        Err(err) => Err((
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": err.to_string() })),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use noyce_store::Database;
    use std::sync::Arc;
    use tokio::sync::Mutex;
    use tower::ServiceExt as _;

    #[tokio::test]
    async fn notification_settings_api_requires_auth_and_persists_changes() {
        let app = build_router(AppState {
            db: Arc::new(Mutex::new(Database::open_in_memory().expect("database"))),
            bearer_token: "notify-token".to_owned(),
            orchestrator: None,
            remote: Arc::new(crate::remote::RemoteManager::new()),
        });

        let unauth = Request::builder()
            .uri("/api/v1/settings/notifications")
            .header("Host", "127.0.0.1")
            .body(Body::empty())
            .expect("request");
        assert_eq!(
            app.clone().oneshot(unauth).await.expect("res").status(),
            StatusCode::UNAUTHORIZED
        );

        let update = Request::builder()
            .method("POST")
            .uri("/api/v1/settings/notifications")
            .header("Host", "127.0.0.1")
            .header("Authorization", "Bearer notify-token")
            .header("Content-Type", "application/json")
            .body(Body::from(
                r#"{"approval_waiting":false,"turn_finished":true,"turn_finished_min_minutes":7,"limit_low":false,"limit_reset":true}"#,
            ))
            .expect("request");
        let save_res = app.clone().oneshot(update).await.expect("save res");
        assert_eq!(save_res.status(), StatusCode::OK);

        let get_req = Request::builder()
            .uri("/api/v1/settings/notifications")
            .header("Host", "127.0.0.1")
            .header("Authorization", "Bearer notify-token")
            .body(Body::empty())
            .expect("request");
        let get_res = app.oneshot(get_req).await.expect("get res");
        assert_eq!(get_res.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(get_res.into_body(), 4096)
            .await
            .expect("body");
        let parsed: noyce_core::notifications::NotificationSettings =
            serde_json::from_slice(&bytes).expect("json");
        assert!(!parsed.approval_waiting);
        assert!(parsed.turn_finished);
        assert_eq!(parsed.turn_finished_min_minutes, 7);
        assert!(!parsed.limit_low);
        assert!(parsed.limit_reset);
    }
}
