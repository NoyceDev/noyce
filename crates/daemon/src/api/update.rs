//! Update status, check and preference handlers.

use super::*;

static RESTART: tokio::sync::Notify = tokio::sync::Notify::const_new();

/// Resolves when a new version is in the place of this one: Noyce has to start again as that.
pub async fn restart_asked() {
    RESTART.notified().await;
}

/// Asks for the restart, once the answer to this request is out.
fn restart_soon() {
    tokio::spawn(async {
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        RESTART.notify_one();
    });
}

#[derive(Deserialize)]
pub(super) struct RestartBody {
    /// The program that was replaced.
    program: std::path::PathBuf,
}

/// `noyce update` replaced a program. This Noyce starts again when it is the one it runs from.
pub(super) async fn update_restart_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(body): Json<RestartBody>,
) -> Result<axum::response::Response, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let real = |path: std::path::PathBuf| std::fs::canonicalize(path).ok();
    let own = noyce_platform::executables::own_program()
        .ok()
        .and_then(real);
    if own.is_none() || own != real(body.program) {
        return Ok((
            StatusCode::CONFLICT,
            Json(serde_json::json!({ "error": "Another copy of Noyce runs here." })),
        )
            .into_response());
    }
    restart_soon();
    Ok(Json(serde_json::json!({ "restarting": true })).into_response())
}

#[derive(Deserialize)]
pub(super) struct UpdatePreferenceBody {
    enabled: bool,
}

pub(super) async fn update_status_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let enabled = crate::update::is_update_enabled(&state.db).await;
    let mut snapshot = crate::update::shared_state().read().await.clone();
    snapshot.auto_update_enabled = enabled;
    // With automatic updates off, a check the person ran by hand still stands; anything staged
    // in the background, or never checked, reads as off.
    let staged = matches!(
        snapshot.state,
        noyce_core::update::UpdateStateKind::Downloading
            | noyce_core::update::UpdateStateKind::Ready
    );
    if !enabled
        && !crate::update::is_going_back(&snapshot)
        && (staged || snapshot.last_checked_at.is_none())
    {
        snapshot.state = noyce_core::update::UpdateStateKind::Disabled;
        snapshot.available_version = None;
        snapshot.downloaded_path = None;
        snapshot.sha256 = None;
    }
    Ok(Json(snapshot))
}

#[derive(Default, Deserialize)]
pub(super) struct UpdateBackBody {
    /// The copy of the chats to go back to as well.
    copy: Option<String>,
}

/// Goes back to the version that ran before this one, at the next restart.
pub(super) async fn update_back_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    body: axum::body::Bytes,
) -> Result<axum::response::Response, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    // The app of an older version, still open on a phone, sends nothing.
    let asked: UpdateBackBody = if body.is_empty() {
        UpdateBackBody::default()
    } else {
        serde_json::from_slice(&body).map_err(|_| StatusCode::BAD_REQUEST)?
    };
    let copy = asked.copy;
    let copies = copies_of(&state);
    let done = crate::update::go_back().await.and_then(|status| {
        // The wish is for that version alone: this one would only change the copy again.
        match (&copy, &status.available_version) {
            (Some(name), Some(version)) => copies
                .ask(name, Some(version))
                .map_err(|error| error.to_string())?,
            _ => copies.forget_asked(),
        }
        Ok(status)
    });
    Ok(match done {
        Ok(status) => Json(status).into_response(),
        Err(message) => (
            StatusCode::CONFLICT,
            Json(serde_json::json!({ "error": message })),
        )
            .into_response(),
    })
}

/// Installs the version Noyce holds back, because the person asked for it.
pub(super) async fn update_allow_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    Ok(Json(crate::update::allow_held(&state.db).await))
}

/// Runs the package manager that installed this copy.
pub(super) async fn update_run_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
) -> Result<axum::response::Response, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    Ok(match crate::update::install::run_manager().await {
        Ok((said, restarts)) => {
            if restarts {
                restart_soon();
            }
            Json(serde_json::json!({ "updated": said })).into_response()
        }
        Err(message) => (
            StatusCode::CONFLICT,
            Json(serde_json::json!({ "error": message })),
        )
            .into_response(),
    })
}

pub(super) async fn update_check_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let status = crate::update::check_now(&state.db).await;
    Ok(Json(status))
}

pub(super) async fn update_settings_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(body): Json<UpdatePreferenceBody>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let db = Arc::clone(&state.db);
    let enabled = body.enabled;
    tokio::task::spawn_blocking(move || db.blocking_lock().set_auto_update_enabled(enabled))
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let mut snapshot = crate::update::shared_state().write().await;
    snapshot.auto_update_enabled = enabled;
    if !enabled {
        snapshot.state = noyce_core::update::UpdateStateKind::Disabled;
        snapshot.available_version = None;
        snapshot.downloaded_path = None;
        snapshot.sha256 = None;
    } else if snapshot.state == noyce_core::update::UpdateStateKind::Disabled {
        // Not checked yet: leave the time unset so nothing reads this as "up to date", and
        // check now rather than wait up to six hours.
        snapshot.state = noyce_core::update::UpdateStateKind::UpToDate;
        snapshot.last_checked_at = None;
        let db = Arc::clone(&state.db);
        tokio::spawn(async move {
            crate::update::check_now(&db).await;
        });
    }
    Ok(Json(snapshot.clone()))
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

    /// An app from before the copies asks without a body, but names it JSON all the same.
    #[tokio::test]
    async fn going_back_needs_no_body() {
        let app = build_router(AppState {
            db: Arc::new(Mutex::new(Database::open_in_memory().expect("database"))),
            bearer_token: "update-token".to_owned(),
            orchestrator: None,
            remote: Arc::new(crate::remote::RemoteManager::new()),
        });
        for (body, status) in [
            // Nothing to go back to here: that is the handler's own answer.
            ("", StatusCode::CONFLICT),
            ("{}", StatusCode::CONFLICT),
            ("{", StatusCode::BAD_REQUEST),
        ] {
            let request = Request::post("/api/v1/update/back")
                .header("Host", "127.0.0.1")
                .header("Authorization", "Bearer update-token")
                .header("Content-Type", "application/json")
                .body(Body::from(body))
                .expect("request");
            let answer = app.clone().oneshot(request).await.expect("answer");
            assert_eq!(answer.status(), status, "{body:?}");
        }
    }

    #[tokio::test]
    async fn update_status_and_opt_out_endpoints_enforce_auth_and_persist() {
        let app = build_router(AppState {
            db: Arc::new(Mutex::new(Database::open_in_memory().expect("database"))),
            bearer_token: "update-token".to_owned(),
            orchestrator: None,
            remote: Arc::new(crate::remote::RemoteManager::new()),
        });

        let unauth = Request::builder()
            .uri("/api/v1/update/status")
            .header("Host", "127.0.0.1")
            .body(Body::empty())
            .expect("req");
        assert_eq!(
            app.clone().oneshot(unauth).await.expect("res").status(),
            StatusCode::UNAUTHORIZED
        );

        let opt_out = Request::builder()
            .method("POST")
            .uri("/api/v1/settings/update")
            .header("Host", "127.0.0.1")
            .header("Authorization", "Bearer update-token")
            .header("Content-Type", "application/json")
            .body(Body::from(r#"{"enabled":false}"#))
            .expect("req");
        let save_res = app.clone().oneshot(opt_out).await.expect("res");
        assert_eq!(save_res.status(), StatusCode::OK);

        let status_req = Request::builder()
            .uri("/api/v1/update/status")
            .header("Host", "127.0.0.1")
            .header("Authorization", "Bearer update-token")
            .body(Body::empty())
            .expect("req");
        let status_res = app.oneshot(status_req).await.expect("res");
        assert_eq!(status_res.status(), StatusCode::OK);
        let body = axum::body::to_bytes(status_res.into_body(), 4096)
            .await
            .expect("bytes");
        let parsed: noyce_core::update::UpdateStatus = serde_json::from_slice(&body).expect("json");
        assert!(!parsed.auto_update_enabled);
        assert_eq!(parsed.state, noyce_core::update::UpdateStateKind::Disabled);
    }
}
