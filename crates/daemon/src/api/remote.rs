//! Remote device, status and revoke handlers.

use super::*;

/// Shown when a device action needs the Noyce account but this computer is not signed in.
const NOT_SIGNED_IN: &str = "This computer is not signed in to a Noyce account, so phone access cannot change. Sign in from the Noyce app under Settings > Account, or run `noyce account login`, then retry.";

pub(super) async fn remote_devices_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
) -> Result<Json<Value>, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    Ok(Json(state.remote.devices.view().await))
}

pub(super) async fn remote_device_action_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(payload): Json<Value>,
) -> Result<axum::response::Response, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    // The account service was unreachable or refused: say what did not happen and what to do.
    let failed = |what: &str| {
        let error = format!(
            "{what} Noyce could not reach your account. Check your internet connection, then try again."
        );
        (StatusCode::BAD_GATEWAY, Json(json!({ "error": error }))).into_response()
    };
    // A refusal callers (the app and `noyce host`) can show as is: what happened and what to do.
    let refuse =
        |status: StatusCode, error: &str| (status, Json(json!({ "error": error }))).into_response();
    if payload["type"] == "enable_account_access" && payload["remote_access_confirmed"] != true {
        return Ok(refuse(
            StatusCode::PRECONDITION_REQUIRED,
            "Phone access was not turned on because it was not confirmed. Confirm it in the Noyce app, or run `noyce host enroll --confirm`.",
        ));
    }
    let client = crate::loopback_http::client_builder()
        .timeout(std::time::Duration::from_secs(10))
        .build()
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let Ok(Some(auth)) = crate::sync::read_cloud_auth(&client, &session_file_path()).await else {
        return Ok(refuse(StatusCode::UNAUTHORIZED, NOT_SIGNED_IN));
    };

    match payload["type"].as_str() {
        Some(kind @ ("enable_account_access" | "disable_account_access")) => {
            let on = kind == "enable_account_access";
            if state
                .remote
                .devices
                .set_account_access(&client, &auth, on)
                .await
                .is_err()
            {
                return Ok(failed(if on {
                    "Phone access was not turned on."
                } else {
                    "Phone access is off on this desktop, but your account still shows it as on."
                }));
            }
            {
                let db = state.db.lock().await;
                let _ = crate::remote_scope::apply_update(&db, &json!({ "enabled": on }));
            }
            if on {
                state.remote.devices.notify_changed();
            } else {
                state.remote.devices.suspend_rooms().await;
            }
            crate::changes::notify(crate::changes::DEVICES, Vec::new());
        }
        Some("remove_device") => {
            let Some(device_id) = payload["device_id"]
                .as_str()
                .filter(|id| crate::account_devices::is_hex(id, 32))
            else {
                return Ok(refuse(
                    StatusCode::BAD_REQUEST,
                    "That is not a device ID. Use the 32-character ID that `noyce host status` lists under devices.",
                ));
            };
            if state
                .remote
                .devices
                .remove_device(&client, &auth, device_id)
                .await
                .is_err()
            {
                return Ok(failed(
                    "The device was not removed and can still open this desktop.",
                ));
            }
        }
        // After a device was lost: the person's yes, given at this computer.
        Some("let_in") => {
            let code = payload["code"].as_str().unwrap_or_default();
            let device = payload["device_id"].as_str();
            match state.remote.devices.let_in(device, code).await {
                Ok(true) => crate::changes::notify(crate::changes::DEVICES, Vec::new()),
                Ok(false) => {
                    return Ok(refuse(
                        StatusCode::NOT_FOUND,
                        "No device with this code is waiting. Compare the code on its screen again.",
                    ));
                }
                Err(_) => {
                    return Ok(refuse(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        "The device was not let in, because Noyce could not save it on this computer.",
                    ));
                }
            }
        }
        _ => {
            return Ok(refuse(
                StatusCode::BAD_REQUEST,
                "Unknown device action. Use enable_account_access, disable_account_access, let_in or remove_device.",
            ));
        }
    }
    Ok(Json(state.remote.devices.view().await).into_response())
}

/// I lost a device (`account_devices::lost`): what the step would act on and what is still to do.
/// Only on this computer: a phone asks the account itself, and no room reaches this.
pub(super) async fn lost_device_get_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
) -> Result<Json<Value>, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    lost_device(&state, None).await.map(Json)
}

/// The step itself, or a yes for a device that asks at another computer.
pub(super) async fn lost_device_post_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(payload): Json<Value>,
) -> Result<Json<Value>, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    lost_device(&state, Some(payload)).await.map(Json)
}

async fn lost_device(state: &AppState, payload: Option<Value>) -> Result<Value, StatusCode> {
    let client = crate::loopback_http::client_builder()
        .timeout(std::time::Duration::from_secs(15))
        .build()
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let error = |message: &str| json!({"type": "error", "message": message});
    let auth = match crate::sync::read_cloud_auth(&client, &session_file_path()).await {
        Ok(Some(auth)) => auth,
        Ok(None) => return Ok(json!({"type": "lost_device", "signed_in": false})),
        Err(_) => {
            return Ok(error(
                "Noyce could not reach your account. Check your internet connection, then try again.",
            ));
        }
    };
    let devices = &state.remote.devices;
    let mut reply = match payload {
        None => devices.lost_view(&client, &auth).await,
        Some(payload) => match devices
            .lost_command(&client, &auth, &state.db, &payload)
            .await
        {
            Ok(reply) => reply,
            Err(message) => return Ok(error(message)),
        },
    };
    reply["signed_in"] = json!(true);
    Ok(reply)
}

pub(super) async fn remote_status_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    Ok(Json(json!(state.remote.status().await)))
}

pub(super) async fn remote_toggle_get_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
) -> Result<Json<Value>, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let status = crate::remote_scope::status_json(&*state.db.lock().await);
    let access = state.remote.devices.account_access().await;
    Ok(Json(crate::remote_scope::with_account_access(
        status, access,
    )))
}

pub(super) async fn remote_toggle_post_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(payload): Json<Value>,
) -> Result<axum::response::Response, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    // One switch: turning it (or its lock option) on also gives this computer phone access
    // through the account, so nothing else needs turning on.
    let mut payload = payload;
    let turns_on = ["enabled", "auto_on_lock"]
        .iter()
        .any(|field| payload.get(*field).and_then(Value::as_bool) == Some(true));
    if turns_on && !state.remote.devices.account_access().await {
        let refuse = |status: StatusCode, error: &str| {
            Ok((status, Json(json!({ "error": error }))).into_response())
        };
        let client = crate::loopback_http::client_builder()
            .timeout(std::time::Duration::from_secs(10))
            .build()
            .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
        let Ok(Some(auth)) = crate::sync::read_cloud_auth(&client, &session_file_path()).await
        else {
            return refuse(StatusCode::UNAUTHORIZED, NOT_SIGNED_IN);
        };
        if state
            .remote
            .devices
            .set_account_access(&client, &auth, true)
            .await
            .is_err()
        {
            return refuse(
                StatusCode::BAD_GATEWAY,
                "Phone access was not turned on. Noyce could not reach your account. Check your internet connection, then try again.",
            );
        }
        // Only what this change turns on is on, not a switch an older version left saved.
        if payload.get("enabled").is_none() {
            payload["enabled"] = json!(false);
        }
    }
    let result = {
        let db = state.db.lock().await;
        crate::remote_scope::apply_update(&db, &payload)
    };
    let status = match result {
        Ok(status) => status,
        Err(message) => {
            return Ok((
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": message })),
            )
                .into_response());
        }
    };
    let status = crate::remote_scope::with_account_access(
        status,
        state.remote.devices.account_access().await,
    );
    if status["effective_enabled"] == true {
        state.remote.devices.notify_changed();
    } else {
        state.remote.devices.suspend_rooms().await;
    }
    crate::changes::notify(crate::changes::DEVICES, Vec::new());
    Ok(Json(status).into_response())
}

pub(super) async fn session_remote_post_handler(
    headers: HeaderMap,
    Path(id): Path<String>,
    State(state): State<AppState>,
    Json(payload): Json<Value>,
) -> Result<axum::response::Response, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let Some(exposed) = payload
        .get("remote_exposed")
        .or_else(|| payload.get("exposed"))
        .and_then(Value::as_bool)
    else {
        return Ok((
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "Provide boolean remote_exposed." })),
        )
            .into_response());
    };
    let (found, hidden, updated) = {
        let db = state.db.lock().await;
        let root = db.conversation_id(&id).unwrap_or_else(|_| id.clone());
        let known = db.session_exists(&id).unwrap_or(false)
            || db.session_exists(&root).unwrap_or(false)
            || db.conversation_launch(&root).ok().flatten().is_some();
        let is_hidden = db
            .hidden_conversations()
            .is_ok_and(|set| set.contains(&id) || set.contains(&root));
        if !known || is_hidden {
            (false, is_hidden, Err(root))
        } else {
            let res = db
                .set_conversation_remote_exposed(&root, exposed)
                .map(|()| root)
                .map_err(|e| e.to_string());
            (true, false, res)
        }
    };
    if !found || hidden {
        return Ok((
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "Conversation was not found." })),
        )
            .into_response());
    }
    match updated {
        Ok(root) => {
            crate::changes::notify(crate::changes::CHATS, Vec::new());
            Ok(Json(json!({
                "ok": true,
                "session_id": root,
                "remote_exposed": exposed,
            }))
            .into_response())
        }
        Err(err) => Ok((
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": format!("Could not update Remote setting: {err}") })),
        )
            .into_response()),
    }
}

pub(super) async fn remote_revoke_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    state
        .remote
        .devices
        .disconnect()
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let revoked = state
        .remote
        .revoke()
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(json!({"ok": true, "revoked": revoked})))
}

/// The people the owner lets see chosen chats, and what they suggested. Only here: a guest or a
/// phone has no way to it.
pub(super) async fn guests_get_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    axum::extract::Query(asked): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> Result<Json<Value>, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let chat = asked.get("chat").map(String::as_str);
    Ok(Json(crate::guest_link::list(&state.db, chat).await))
}

pub(super) async fn guests_post_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(request): Json<Value>,
) -> Result<axum::response::Response, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    Ok(
        match crate::guest_link::command(&state.db, &request).await {
            Ok(said) => Json(said).into_response(),
            Err(why) => (StatusCode::CONFLICT, Json(json!({ "error": why }))).into_response(),
        },
    )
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
    async fn remote_needs_explicit_consent_but_sign_in_does_not_turn_it_on() {
        let app = build_router(AppState {
            db: Arc::new(Mutex::new(Database::open_in_memory().expect("database"))),
            bearer_token: "consent-test".into(),
            orchestrator: None,
            remote: Arc::new(crate::remote::RemoteManager::new()),
        });
        let post = |path: &str, body: &'static str| {
            Request::builder()
                .method("POST")
                .uri(path)
                .header("Host", "127.0.0.1")
                .header("Authorization", "Bearer consent-test")
                .header("Content-Type", "application/json")
                .body(Body::from(body))
                .expect("request")
        };
        assert_eq!(
            app.clone()
                .oneshot(post(
                    "/api/v1/remote/devices",
                    r#"{"type":"enable_account_access"}"#
                ))
                .await
                .expect("response")
                .status(),
            StatusCode::PRECONDITION_REQUIRED,
            "Remote must require explicit account-wide consent before any network or write"
        );
        // Signing in asks for no Remote consent because it no longer turns Remote on. A request
        // without credentials fails validation before any network call.
        assert_eq!(
            app.clone()
                .oneshot(post("/api/v1/auth/signin", "{}"))
                .await
                .expect("response")
                .status(),
            StatusCode::BAD_REQUEST
        );
    }

    #[tokio::test]
    async fn device_actions_say_how_to_recover_when_unconfirmed_or_signed_out() {
        // Runs in a child process with an empty Noyce home, so this computer is signed out.
        if std::env::var_os("NOYCE_TEST_SIGNED_OUT").is_none() {
            let home = tempfile::tempdir().expect("isolated home");
            let output =
                std::process::Command::new(std::env::current_exe().expect("test executable"))
                    .args([
                        "--exact",
                        "api::remote::tests::device_actions_say_how_to_recover_when_unconfirmed_or_signed_out",
                    ])
                    .env("NOYCE_HOME", home.path())
                    .env("NOYCE_TEST_SIGNED_OUT", "1")
                    .output()
                    .expect("isolated test");
            let stdout = String::from_utf8_lossy(&output.stdout);
            assert!(output.status.success(), "{stdout}");
            assert!(
                stdout.contains("1 passed"),
                "the child must run this test: {stdout}"
            );
            return;
        }
        let app = build_router(AppState {
            db: Arc::new(Mutex::new(Database::open_in_memory().expect("database"))),
            bearer_token: "signed-out".into(),
            orchestrator: None,
            remote: Arc::new(crate::remote::RemoteManager::new()),
        });
        let send = |body: &'static str| {
            let app = app.clone();
            async move {
                let response = app
                    .oneshot(
                        Request::builder()
                            .method("POST")
                            .uri("/api/v1/remote/devices")
                            .header("Host", "127.0.0.1")
                            .header("Authorization", "Bearer signed-out")
                            .header("Content-Type", "application/json")
                            .body(Body::from(body))
                            .expect("request"),
                    )
                    .await
                    .expect("response");
                let status = response.status();
                let bytes = axum::body::to_bytes(response.into_body(), 64 * 1024)
                    .await
                    .expect("body");
                let body: Value = serde_json::from_slice(&bytes).expect("JSON error body");
                (
                    status,
                    body["error"].as_str().unwrap_or_default().to_owned(),
                )
            }
        };
        let (status, error) = send(r#"{"type":"enable_account_access"}"#).await;
        assert_eq!(status, StatusCode::PRECONDITION_REQUIRED);
        assert!(error.contains("--confirm"), "{error}");
        let (status, error) =
            send(r#"{"type":"enable_account_access","remote_access_confirmed":true}"#).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert!(error.contains("Settings > Account"), "{error}");
        assert!(error.contains("noyce account login"), "{error}");
        let (status, error) = send(r#"{"type":"remove_device","device_id":"x"}"#).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert!(error.contains("Settings > Account"), "{error}");
    }

    #[tokio::test]
    async fn retired_browser_pairing_endpoint_cannot_start_a_collector() {
        let db = Database::open_in_memory().expect("database");
        let app = build_router(AppState {
            db: Arc::new(Mutex::new(db)),
            bearer_token: "local-test-token".to_owned(),
            orchestrator: None,
            remote: Arc::new(crate::remote::RemoteManager::new()),
        });
        for path in [
            "/api/v1/auth/pair",
            "/api/v1/remote/pairing",
            "/api/v1/remote/confirm",
        ] {
            for method in ["GET", "POST", "DELETE"] {
                let request = Request::builder()
                    .method(method)
                    .uri(path)
                    .header("Host", "127.0.0.1:41738")
                    .header("Authorization", "Bearer local-test-token")
                    .body(Body::empty())
                    .expect("request");
                assert_eq!(
                    app.clone()
                        .oneshot(request)
                        .await
                        .expect("response")
                        .status(),
                    StatusCode::NOT_FOUND
                );
            }
        }
    }

    #[tokio::test]
    async fn remote_pairing_status_and_revoke_endpoints() {
        if std::env::var_os("NOYCE_TEST_ISOLATED_REMOTE").is_none() {
            let home = tempfile::tempdir().expect("isolated home");
            let output =
                std::process::Command::new(std::env::current_exe().expect("test executable"))
                    .args([
                        "--exact",
                        "api::remote::tests::remote_pairing_status_and_revoke_endpoints",
                    ])
                    .env("NOYCE_HOME", home.path())
                    .env("NOYCE_TEST_ISOLATED_REMOTE", "1")
                    .output()
                    .expect("isolated test");
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stdout)
            );
            return;
        }
        let app = build_router(AppState {
            db: Arc::new(Mutex::new(Database::open_in_memory().expect("database"))),
            bearer_token: "remote-token".to_owned(),
            orchestrator: None,
            remote: Arc::new(crate::remote::RemoteManager::new()),
        });

        // 1. GET /api/v1/remote/pairing
        let req_pair = Request::builder()
            .uri("/api/v1/remote/pairing")
            .header("Host", "127.0.0.1")
            .header("Authorization", "Bearer remote-token")
            .body(Body::empty())
            .expect("request");
        let res_pair = app.clone().oneshot(req_pair).await.expect("res");
        assert_ne!(res_pair.status(), StatusCode::OK);

        // 2. GET /api/v1/remote/status
        let req_stat = Request::builder()
            .uri("/api/v1/remote/status")
            .header("Host", "127.0.0.1")
            .header("Authorization", "Bearer remote-token")
            .body(Body::empty())
            .expect("request");
        let res_stat = app.clone().oneshot(req_stat).await.expect("res");
        assert_eq!(res_stat.status(), StatusCode::OK);

        // 3. POST /api/v1/remote/revoke
        let req_rev = Request::builder()
            .method("POST")
            .uri("/api/v1/remote/revoke")
            .header("Host", "127.0.0.1")
            .header("Authorization", "Bearer remote-token")
            .body(Body::empty())
            .expect("request");
        let res_rev = app.clone().oneshot(req_rev).await.expect("res");
        assert_eq!(res_rev.status(), StatusCode::OK);

        // 4. The Remote switch is one switch: without phone access through the account it reads
        // off, turning it on asks for an account first, and turning it off needs none.
        let toggle = |body: Option<&'static str>| {
            let builder = Request::builder()
                .uri("/api/v1/remote/toggle")
                .header("Host", "127.0.0.1")
                .header("Authorization", "Bearer remote-token");
            let request = match body {
                Some(body) => builder
                    .method("POST")
                    .header("Content-Type", "application/json")
                    .body(Body::from(body)),
                None => builder.body(Body::empty()),
            };
            let app = app.clone();
            async move {
                let response = app.oneshot(request.expect("request")).await.expect("res");
                let status = response.status();
                let bytes = axum::body::to_bytes(response.into_body(), 16 * 1024)
                    .await
                    .expect("body");
                (
                    status,
                    serde_json::from_slice::<Value>(&bytes).expect("json"),
                )
            }
        };
        let (status, body) = toggle(None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["account_access"], false);
        assert_eq!(body["effective_enabled"], false);
        let (status, body) = toggle(Some(r#"{"enabled":true,"auto_on_lock":false}"#)).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert!(
            body["error"]
                .as_str()
                .is_some_and(|e| e.contains("Settings > Account"))
        );
        let (status, body) = toggle(Some(r#"{"auto_on_lock":true}"#)).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{body}");
        let (status, body) = toggle(Some(r#"{"enabled":false,"auto_on_lock":false}"#)).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["enabled"], false);
        assert_eq!(body["effective_enabled"], false);
    }
}
